package downloads

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

const (
	stateFileName = "downloads.json"
	stateVersion  = 1
)

type entry struct {
	Job
	URL     string            `json:"url,omitempty"`
	Headers map[string]string `json:"headers,omitempty"`
}

type persistedState struct {
	Version int      `json:"version"`
	Jobs    []*entry `json:"jobs"`
}

type activeDownload struct {
	cancel context.CancelFunc
	reason string // "", "paused", "cancelled", "close", "removed"
	done   chan struct{}
}

// Manager owns the download queue, its files and its persistence file.
type Manager struct {
	dir       string
	statePath string
	opts      Options
	client    *http.Client

	mu      sync.Mutex
	jobs    map[string]*entry
	order   []string
	active  map[string]*activeDownload
	closed  bool
	started bool

	ctx    context.Context
	cancel context.CancelFunc
	wake   chan struct{}
	wg     sync.WaitGroup

	generation atomic.Uint64
}

// Generation increments whenever the observable download state changes,
// allowing callers to cache expensive snapshots without polling every job.
func (m *Manager) Generation() uint64 {
	return m.generation.Load()
}

// NewManager creates (or reopens) a download manager rooted at dir. dir is the
// directory where completed tracks are stored; metadata lives in
// dir/downloads.json. Unless Options.DisableAutoStart is set, the scheduler
// starts immediately.
func NewManager(dir string, opts Options) (*Manager, error) {
	if strings.TrimSpace(dir) == "" {
		return nil, errors.New("downloads: empty directory")
	}
	dir = filepath.Clean(dir)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return nil, err
	}
	if opts.MaxConcurrent <= 0 {
		opts.MaxConcurrent = 2
	}
	if opts.UserAgent == "" {
		opts.UserAgent = "Aura Crossplatform/1.0"
	}
	ctx, cancel := context.WithCancel(context.Background())
	m := &Manager{
		dir:       dir,
		statePath: filepath.Join(dir, stateFileName),
		opts:      opts,
		client:    opts.HTTPClient,
		jobs:      make(map[string]*entry),
		active:    make(map[string]*activeDownload),
		ctx:       ctx,
		cancel:    cancel,
		wake:      make(chan struct{}, 1),
	}
	if m.client == nil {
		m.client = &http.Client{}
	}
	if err := m.load(); err != nil {
		cancel()
		return nil, err
	}
	if !opts.DisableAutoStart {
		m.Start()
	}
	return m, nil
}

func (m *Manager) load() error {
	data, err := os.ReadFile(m.statePath)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	if len(strings.TrimSpace(string(data))) == 0 {
		return nil
	}
	var st persistedState
	if err := json.Unmarshal(data, &st); err != nil {
		return fmt.Errorf("downloads: parse state: %w", err)
	}
	changed := false
	for _, e := range st.Jobs {
		if e == nil {
			continue
		}
		if e.ID == "" {
			e.ID = e.SongID
		}
		if e.SongID == "" {
			e.SongID = e.ID
		}
		if e.ID == "" {
			continue
		}
		if e.Status == StatusDownloading {
			e.Status = StatusWaiting
			e.Error = ""
			changed = true
		}
		if e.Tags != nil {
			e.Tags = append([]string(nil), e.Tags...)
		}
		if e.Headers != nil {
			e.Headers = cloneHeaders(e.Headers)
		}
		if _, dup := m.jobs[e.ID]; dup {
			continue
		}
		m.jobs[e.ID] = e
		m.order = append(m.order, e.ID)
	}
	if changed {
		return m.saveUnlocked()
	}
	return nil
}

func atomicWrite(path string, data []byte, perm os.FileMode) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".downloads-*.tmp")
	if err != nil {
		return err
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)
	if err := tmp.Chmod(perm); err != nil {
		tmp.Close()
		return err
	}
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Sync(); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmpName, path)
}

func (m *Manager) saveLocked() error {
	return m.saveUnlocked()
}

func (m *Manager) saveUnlocked() error {
	m.generation.Add(1)
	st := persistedState{Version: stateVersion, Jobs: make([]*entry, 0, len(m.order))}
	for _, id := range m.order {
		if e, ok := m.jobs[id]; ok {
			st.Jobs = append(st.Jobs, e)
		}
	}
	data, err := json.MarshalIndent(st, "", "  ")
	if err != nil {
		return err
	}
	return atomicWrite(m.statePath, data, 0o600)
}

func (m *Manager) notify() {
	select {
	case m.wake <- struct{}{}:
	default:
	}
}

// Start launches the scheduler. It is idempotent; NewManager already calls it
// unless DisableAutoStart was set.
func (m *Manager) Start() {
	m.mu.Lock()
	if m.closed || m.started {
		m.mu.Unlock()
		return
	}
	m.started = true
	m.mu.Unlock()
	m.wg.Add(1)
	go m.scheduler()
	m.notify()
}

func (m *Manager) scheduler() {
	defer m.wg.Done()
	for {
		m.dispatch()
		m.mu.Lock()
		closed := m.closed
		m.mu.Unlock()
		if closed {
			return
		}
		select {
		case <-m.ctx.Done():
			return
		case <-m.wake:
		}
	}
}

func (m *Manager) dispatch() {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.closed {
		return
	}
	for len(m.active) < m.opts.MaxConcurrent {
		var next *entry
		for _, id := range m.order {
			if _, busy := m.active[id]; busy {
				continue
			}
			e := m.jobs[id]
			if e != nil && e.Status == StatusWaiting {
				next = e
				break
			}
		}
		if next == nil {
			return
		}
		if next.FilePath == "" {
			ext, _ := initialExt(next.Job, next.URL)
			next.FilePath = m.allocatePathLocked(next.ID, next.Job, ext)
		}
		ctx, cancel := context.WithCancel(m.ctx)
		a := &activeDownload{cancel: cancel, done: make(chan struct{})}
		next.Status = StatusDownloading
		next.Error = ""
		next.UpdatedAt = time.Now().UTC()
		m.active[next.ID] = a
		m.saveLocked()
		id := next.ID
		m.wg.Add(1)
		go m.runDownload(id, ctx, a)
	}
}

func (m *Manager) allocatePathLocked(excludeID string, job Job, ext string) string {
	base := sanitizeBaseName(job)
	used := make(map[string]bool, len(m.jobs))
	for id, e := range m.jobs {
		if id == excludeID {
			continue
		}
		if e.FilePath != "" {
			used[e.FilePath] = true
		}
	}
	for n := 1; ; n++ {
		nameBase := base
		if n > 1 {
			nameBase = fmt.Sprintf("%s (%d)", base, n)
		}
		name := makeFilename(nameBase, ext)
		full := filepath.Join(m.dir, name)
		if used[full] {
			continue
		}
		if _, err := os.Stat(full); err == nil {
			continue
		}
		return full
	}
}

func normalizeJob(item Job) (Job, error) {
	id := strings.TrimSpace(item.ID)
	if id == "" {
		id = strings.TrimSpace(item.SongID)
	}
	if id == "" {
		return item, errors.New("downloads: missing job/song id")
	}
	if strings.TrimSpace(item.SongID) == "" {
		item.SongID = id
	}
	if strings.TrimSpace(item.ID) == "" {
		item.ID = id
	}
	item.Status = StatusWaiting
	item.Progress = 0
	item.TotalBytes = 0
	item.DoneBytes = 0
	item.Error = ""
	item.FilePath = ""
	return item, nil
}

func sameFileExists(path string) bool {
	_, err := os.Stat(path)
	return err == nil
}

// Enqueue adds a job to the queue. Duplicate enqueues for the same ID are
// deduplicated: an existing waiting/downloading/paused/completed job returns
// its ID without creating another row; a failed/cancelled job is reset to
// waiting. Returns the job ID.
func (m *Manager) Enqueue(item Job, rawURL string, headers map[string]string) (string, error) {
	if strings.TrimSpace(rawURL) == "" {
		return "", errors.New("downloads: empty url")
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.closed {
		return "", errors.New("downloads: manager closed")
	}
	job, err := normalizeJob(item)
	if err != nil {
		return "", err
	}
	id, err := m.enqueueLocked(job, item, rawURL, headers)
	if err != nil {
		return "", err
	}
	if err := m.saveLocked(); err != nil {
		return id, err
	}
	m.notify()
	return id, nil
}

// EnqueueBatch enqueues valid requests and returns their IDs in order.
// Invalid requests (missing ID or URL) are skipped.
func (m *Manager) EnqueueBatch(reqs []EnqueueRequest) []string {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.closed {
		return nil
	}
	ids := make([]string, 0, len(reqs))
	changed := false
	for _, r := range reqs {
		if strings.TrimSpace(r.URL) == "" {
			continue
		}
		job, err := normalizeJob(r.Job)
		if err != nil {
			continue
		}
		id, err := m.enqueueLocked(job, r.Job, r.URL, r.Headers)
		if err != nil {
			continue
		}
		ids = append(ids, id)
		changed = true
	}
	if changed {
		_ = m.saveLocked()
		m.notify()
	}
	return ids
}

func (m *Manager) enqueueLocked(job, original Job, rawURL string, headers map[string]string) (string, error) {
	now := time.Now().UTC()
	existing, ok := m.jobs[job.ID]
	if !ok && job.SongID != "" {
		for _, id := range m.order {
			if e := m.jobs[id]; e != nil && e.SongID == job.SongID {
				existing, ok = e, true
				break
			}
		}
	}
	if ok {
		switch existing.Status {
		case StatusCompleted:
			if existing.FilePath != "" && sameFileExists(existing.FilePath) {
				return existing.ID, nil
			}
			existing.Status = StatusWaiting
			existing.Progress = 0
			existing.DoneBytes = 0
			existing.TotalBytes = 0
			existing.Error = ""
			existing.FilePath = ""
			existing.URL = rawURL
			existing.Headers = cloneHeaders(headers)
			existing.UpdatedAt = now
			return existing.ID, nil
		case StatusWaiting, StatusDownloading, StatusPaused:
			return existing.ID, nil
		case StatusFailed, StatusCancelled:
			mergeJobFields(&existing.Job, original)
			existing.Status = StatusWaiting
			existing.Error = ""
			existing.URL = rawURL
			existing.Headers = cloneHeaders(headers)
			existing.UpdatedAt = now
			if existing.FilePath == "" || !sameFileExists(existing.FilePath+".part") {
				existing.FilePath = ""
				existing.Progress = 0
				existing.DoneBytes = 0
				existing.TotalBytes = 0
			}
			return existing.ID, nil
		}
	}
	job.CreatedAt = now
	job.UpdatedAt = now
	e := &entry{Job: job, URL: rawURL, Headers: cloneHeaders(headers)}
	m.jobs[job.ID] = e
	m.order = append(m.order, job.ID)
	return job.ID, nil
}

func mergeJobFields(dst *Job, src Job) {
	if src.Title != "" {
		dst.Title = src.Title
	}
	if src.Artist != "" {
		dst.Artist = src.Artist
	}
	if src.Album != "" {
		dst.Album = src.Album
	}
	if src.CoverArt != "" {
		dst.CoverArt = src.CoverArt
	}
	if src.Duration != 0 {
		dst.Duration = src.Duration
	}
	if src.Suffix != "" {
		dst.Suffix = src.Suffix
	}
	if src.Group != "" {
		dst.Group = src.Group
	}
	if src.Source != "" {
		dst.Source = src.Source
	}
	if len(src.Tags) > 0 {
		dst.Tags = append([]string(nil), src.Tags...)
	}
}

func cloneHeaders(in map[string]string) map[string]string {
	if in == nil {
		return nil
	}
	out := make(map[string]string, len(in))
	for k, v := range in {
		out[k] = v
	}
	return out
}

func copyJob(j Job) Job {
	if j.Tags != nil {
		j.Tags = append([]string(nil), j.Tags...)
	}
	return j
}

// Pause pauses a waiting or downloading job. Partial data is kept for a
// later Range resume. Pausing an already paused job is a no-op.
func (m *Manager) Pause(id string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	e, ok := m.jobs[id]
	if !ok {
		return ErrNotFound
	}
	now := time.Now().UTC()
	switch e.Status {
	case StatusWaiting:
		e.Status = StatusPaused
		e.UpdatedAt = now
		return m.saveLocked()
	case StatusDownloading:
		if a, ok := m.active[id]; ok {
			a.reason = "paused"
			a.cancel()
		}
		e.Status = StatusPaused
		e.UpdatedAt = now
		return m.saveLocked()
	case StatusPaused:
		return nil
	default:
		return ErrInvalidState
	}
}

// Resume puts a paused job back into the waiting queue.
func (m *Manager) Resume(id string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	e, ok := m.jobs[id]
	if !ok {
		return ErrNotFound
	}
	switch e.Status {
	case StatusPaused:
		e.Status = StatusWaiting
		e.Error = ""
		e.UpdatedAt = time.Now().UTC()
		if err := m.saveLocked(); err != nil {
			return err
		}
		m.notify()
		return nil
	case StatusWaiting, StatusDownloading:
		return nil
	default:
		return ErrInvalidState
	}
}

// Cancel stops a job and discards its partial data. Cancelling a completed
// job returns ErrInvalidState.
func (m *Manager) Cancel(id string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	e, ok := m.jobs[id]
	if !ok {
		return ErrNotFound
	}
	now := time.Now().UTC()
	switch e.Status {
	case StatusWaiting:
		path := e.FilePath
		e.Status = StatusCancelled
		e.Error = ""
		e.Progress = 0
		e.TotalBytes = 0
		e.DoneBytes = 0
		e.FilePath = ""
		e.UpdatedAt = now
		err := m.saveLocked()
		if path != "" {
			_ = os.Remove(path + ".part")
		}
		return err
	case StatusPaused:
		path := e.FilePath
		e.Status = StatusCancelled
		e.Error = ""
		e.Progress = 0
		e.TotalBytes = 0
		e.DoneBytes = 0
		e.FilePath = ""
		e.UpdatedAt = now
		err := m.saveLocked()
		if path != "" {
			_ = os.Remove(path + ".part")
		}
		return err
	case StatusDownloading:
		if a, ok := m.active[id]; ok {
			a.reason = "cancelled"
			a.cancel()
		}
		e.Status = StatusCancelled
		e.Error = ""
		e.Progress = 0
		e.TotalBytes = 0
		e.DoneBytes = 0
		e.UpdatedAt = now
		return m.saveLocked()
	case StatusCancelled:
		return nil
	default:
		return ErrInvalidState
	}
}

// Retry requeues a failed or cancelled job. If a .part file exists the
// transfer resumes from its size, otherwise it starts over.
func (m *Manager) Retry(id string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	e, ok := m.jobs[id]
	if !ok {
		return ErrNotFound
	}
	switch e.Status {
	case StatusFailed, StatusCancelled:
		e.Status = StatusWaiting
		e.Error = ""
		e.UpdatedAt = time.Now().UTC()
		if e.FilePath == "" || !sameFileExists(e.FilePath+".part") {
			e.FilePath = ""
			e.Progress = 0
			e.TotalBytes = 0
			e.DoneBytes = 0
		}
		if err := m.saveLocked(); err != nil {
			return err
		}
		m.notify()
		return nil
	case StatusWaiting, StatusDownloading:
		return nil
	default:
		return ErrInvalidState
	}
}

// Remove deletes a job from the queue. If deleteFile is true the completed
// file is removed as well; if that removal fails the job is kept so the UI
// does not claim the file is gone while it is still on disk. In-flight
// transfers are cancelled first.
func (m *Manager) Remove(id string, deleteFile bool) error {
	m.mu.Lock()
	e, ok := m.jobs[id]
	if !ok {
		m.mu.Unlock()
		return ErrNotFound
	}
	filePath := e.FilePath
	a := m.active[id]
	if a != nil {
		a.reason = "removed"
		a.cancel()
	}
	m.mu.Unlock()

	if a != nil {
		<-a.done
	}
	if filePath != "" {
		if deleteFile {
			if err := os.Remove(filePath); err != nil && !errors.Is(err, os.ErrNotExist) {
				return fmt.Errorf("downloads: delete file: %w", err)
			}
		}
		_ = os.Remove(filePath + ".part")
	}

	m.mu.Lock()
	defer m.mu.Unlock()
	if _, ok := m.jobs[id]; !ok {
		return nil
	}
	delete(m.jobs, id)
	m.order = removeOrderID(m.order, id)
	return m.saveLocked()
}

func removeOrderID(order []string, id string) []string {
	out := order[:0]
	for _, v := range order {
		if v != id {
			out = append(out, v)
		}
	}
	return out
}

// ClearCompleted removes only failed and cancelled queue entries. Completed
// downloads are deliberately kept: they are the user's downloaded library and
// must remain tracked (use Remove/DeleteAll to delete files).
func (m *Manager) ClearCompleted() error {
	m.mu.Lock()
	var parts []string
	kept := m.order[:0]
	for _, id := range m.order {
		e, ok := m.jobs[id]
		if !ok {
			continue
		}
		if e.Status == StatusFailed || e.Status == StatusCancelled {
			if _, busy := m.active[id]; !busy {
				if e.FilePath != "" {
					parts = append(parts, e.FilePath+".part")
				}
				delete(m.jobs, id)
				continue
			}
		}
		kept = append(kept, id)
	}
	m.order = kept
	err := m.saveLocked()
	m.mu.Unlock()
	for _, f := range parts {
		_ = os.Remove(f)
	}
	return err
}

// DeleteAll cancels every transfer, removes all jobs and deletes their files.
func (m *Manager) DeleteAll() error {
	m.mu.Lock()
	var files []string
	var dones []chan struct{}
	for id, a := range m.active {
		a.reason = "removed"
		a.cancel()
		dones = append(dones, a.done)
		_ = id
	}
	for _, id := range m.order {
		if e, ok := m.jobs[id]; ok && e.FilePath != "" {
			files = append(files, e.FilePath, e.FilePath+".part")
		}
	}
	m.jobs = make(map[string]*entry)
	m.order = nil
	err := m.saveLocked()
	m.mu.Unlock()
	for _, ch := range dones {
		<-ch
	}
	for _, f := range files {
		_ = os.Remove(f)
	}
	return err
}

// Get returns a copy of one job.
func (m *Manager) Get(id string) (Job, bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	e, ok := m.jobs[id]
	if !ok {
		return Job{}, false
	}
	return copyJob(e.Job), true
}

// Jobs returns copies of all jobs in enqueue order.
func (m *Manager) Jobs() []Job {
	m.mu.Lock()
	defer m.mu.Unlock()
	out := make([]Job, 0, len(m.order))
	for _, id := range m.order {
		if e, ok := m.jobs[id]; ok {
			out = append(out, copyJob(e.Job))
		}
	}
	return out
}

// LocalPath returns the on-disk path of a completed download. Lookup accepts
// either the job ID or the song ID.
func (m *Manager) LocalPath(songID string) (string, bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if e, ok := m.jobs[songID]; ok && e.Status == StatusCompleted && e.FilePath != "" {
		return e.FilePath, true
	}
	for _, id := range m.order {
		e := m.jobs[id]
		if e != nil && e.SongID == songID && e.Status == StatusCompleted && e.FilePath != "" {
			return e.FilePath, true
		}
	}
	return "", false
}

// Stats summarizes all jobs.
func (m *Manager) Stats() Stats {
	m.mu.Lock()
	defer m.mu.Unlock()
	s := Stats{Active: len(m.active)}
	for _, id := range m.order {
		e, ok := m.jobs[id]
		if !ok {
			continue
		}
		s.Total++
		switch e.Status {
		case StatusWaiting:
			s.Waiting++
		case StatusDownloading:
			s.Downloading++
		case StatusPaused:
			s.Paused++
		case StatusCompleted:
			s.Completed++
		case StatusFailed:
			s.Failed++
		case StatusCancelled:
			s.Cancelled++
		}
		s.DoneBytes += e.DoneBytes
		s.TotalBytes += e.TotalBytes
	}
	return s
}

// ActiveCount reports the number of transfers currently running.
func (m *Manager) ActiveCount() int {
	m.mu.Lock()
	defer m.mu.Unlock()
	return len(m.active)
}

// GroupProgress reports completed/total counts for jobs carrying group.
func (m *Manager) GroupProgress(group string) (completed, total int) {
	m.mu.Lock()
	defer m.mu.Unlock()
	for _, e := range m.jobs {
		if e.Group != group {
			continue
		}
		total++
		if e.Status == StatusCompleted {
			completed++
		}
	}
	return completed, total
}

func (m *Manager) isIdleLocked() bool {
	if len(m.active) > 0 {
		return false
	}
	for _, e := range m.jobs {
		if e.Status == StatusWaiting || e.Status == StatusDownloading {
			return false
		}
	}
	return true
}

// WaitIdle blocks until no job is waiting or downloading, or until ctx is done.
func (m *Manager) WaitIdle(ctx context.Context) error {
	ticker := time.NewTicker(10 * time.Millisecond)
	defer ticker.Stop()
	for {
		m.mu.Lock()
		idle := m.closed || m.isIdleLocked()
		m.mu.Unlock()
		if idle {
			return nil
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-ticker.C:
		}
	}
}

// Close stops the scheduler and all workers, cancels in-flight transfers
// (leaving them waiting with their .part files for a later resume), and saves
// the queue state. Close is idempotent.
func (m *Manager) Close() error {
	m.mu.Lock()
	if m.closed {
		m.mu.Unlock()
		return nil
	}
	m.closed = true
	now := time.Now().UTC()
	for id, a := range m.active {
		a.reason = "close"
		if e, ok := m.jobs[id]; ok && e.Status == StatusDownloading {
			e.Status = StatusWaiting
			e.Error = ""
			e.UpdatedAt = now
		}
		a.cancel()
	}
	m.cancel()
	m.mu.Unlock()

	m.wg.Wait()

	m.mu.Lock()
	defer m.mu.Unlock()
	return m.saveLocked()
}
