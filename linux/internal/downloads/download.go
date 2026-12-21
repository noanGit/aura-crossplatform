package downloads

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

const (
	copyBufferSize    = 32 * 1024
	progressSaveEvery = 500 * time.Millisecond
	progressSaveDelta = 0.01
)

func (m *Manager) runDownload(id string, ctx context.Context, a *activeDownload) {
	defer m.wg.Done()
	defer func() {
		m.mu.Lock()
		if m.active[id] == a {
			delete(m.active, id)
		}
		m.mu.Unlock()
		close(a.done)
		m.notify()
	}()

	m.mu.Lock()
	e, ok := m.jobs[id]
	if !ok {
		m.mu.Unlock()
		return
	}
	rawURL := e.URL
	headers := cloneHeaders(e.Headers)
	job := copyJob(e.Job)
	filePath := e.FilePath
	m.mu.Unlock()

	if filePath == "" {
		m.failDownload(id, a, errors.New("downloads: no destination path"))
		return
	}

	if m.opts.SpaceChecker != nil && m.opts.MinFreeBytes > 0 {
		if free, err := m.opts.SpaceChecker(m.dir); err == nil && free < m.opts.MinFreeBytes {
			m.failDownload(id, a, fmt.Errorf("downloads: insufficient disk space (%d bytes free)", free))
			return
		}
	}

	partPath := filePath + ".part"
	var existing int64
	if st, err := os.Stat(partPath); err == nil && st.Mode().IsRegular() {
		existing = st.Size()
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, rawURL, nil)
	if err != nil {
		m.failDownload(id, a, err)
		return
	}
	req.Header.Set("User-Agent", m.opts.UserAgent)
	for k, v := range headers {
		req.Header.Set(k, v)
	}
	if existing > 0 {
		req.Header.Set("Range", fmt.Sprintf("bytes=%d-", existing))
	}

	resp, err := m.client.Do(req)
	if err != nil {
		if ctx.Err() != nil {
			m.handleInterrupted(id, a, partPath)
			return
		}
		m.failDownload(id, a, err)
		return
	}
	defer resp.Body.Close()

	if resp.StatusCode == http.StatusRequestedRangeNotSatisfiable {
		_, total, ok := parseContentRange(resp.Header.Get("Content-Range"))
		if existing > 0 && ok && total > 0 && existing == total {
			m.finishCompleted(id, a, partPath, filePath, existing)
			return
		}
		_ = os.Remove(partPath)
		m.failDownload(id, a, fmt.Errorf("http status %d", resp.StatusCode))
		return
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		m.failDownload(id, a, fmt.Errorf("http status %d", resp.StatusCode))
		return
	}

	// If neither metadata nor URL supplied an extension, the Content-Type
	// from the response is authoritative.
	_, explicit := initialExt(job, rawURL)
	if !explicit {
		if ctExt := extFromContentType(resp.Header.Get("Content-Type")); ctExt != "" {
			curExt := normalizeExt(strings.TrimPrefix(filepath.Ext(filePath), "."))
			if !strings.EqualFold(ctExt, curExt) {
				if newPath, ok := m.changePathExt(id, ctExt, filePath); ok && newPath != "" {
					filePath = newPath
					partPath = filePath + ".part"
				}
			}
		}
	}

	done := int64(0)
	total := int64(0)
	resuming := false
	if resp.StatusCode == http.StatusPartialContent {
		start, crTotal, ok := parseContentRange(resp.Header.Get("Content-Range"))
		switch {
		case ok:
			switch {
			case start == existing && existing > 0:
				resuming = true
				done = existing
			case start == 0:
				resuming = false
				done = 0
			case existing == 0:
				m.failDownload(id, a, fmt.Errorf("downloads: server resumed at byte %d without partial file", start))
				return
			default:
				m.failDownload(id, a, fmt.Errorf("downloads: unexpected Content-Range start %d (have %d)", start, existing))
				return
			}
		default:
			if existing > 0 {
				resuming = true
				done = existing
			}
		}
		total = crTotal
		if total <= 0 && resp.ContentLength > 0 {
			total = done + resp.ContentLength
		}
	} else {
		// 200 (or another 2xx): the server sent the whole entity from byte 0,
		// so any previous partial file must be discarded.
		resuming = false
		done = 0
		if resp.ContentLength > 0 {
			total = resp.ContentLength
		}
	}

	flags := os.O_CREATE | os.O_WRONLY
	if resuming {
		flags |= os.O_APPEND
	} else {
		flags |= os.O_TRUNC
	}
	f, err := os.OpenFile(partPath, flags, 0o600)
	if err != nil {
		m.failDownload(id, a, err)
		return
	}
	closed := false
	defer func() {
		if !closed {
			f.Close()
		}
	}()

	m.mu.Lock()
	e = m.jobs[id]
	if e == nil || e.Status != StatusDownloading || a.reason != "" || ctx.Err() != nil {
		m.mu.Unlock()
		f.Close()
		closed = true
		m.handleInterrupted(id, a, partPath)
		return
	}
	e.DoneBytes = done
	e.TotalBytes = total
	if total > 0 {
		e.Progress = clampProgress(float64(done) / float64(total))
	} else {
		e.Progress = 0
	}
	e.UpdatedAt = time.Now().UTC()
	m.saveLocked()
	m.mu.Unlock()

	buf := make([]byte, copyBufferSize)
	copied := int64(0)
	lastSave := time.Now()
	lastPct := -1.0
	var copyErr error
	for {
		if err := ctx.Err(); err != nil {
			copyErr = err
			break
		}
		n, rerr := resp.Body.Read(buf)
		if n > 0 {
			if _, werr := f.Write(buf[:n]); werr != nil {
				copyErr = werr
				break
			}
			copied += int64(n)
			now := time.Now()
			doneNow := done + copied
			pct := 0.0
			if total > 0 {
				pct = clampProgress(float64(doneNow) / float64(total))
			}
			m.updateProgress(id, a, doneNow, total, pct, &lastSave, &lastPct, now)
		}
		if rerr != nil {
			if !errors.Is(rerr, io.EOF) {
				copyErr = rerr
			}
			break
		}
	}

	closeErr := f.Close()
	closed = true

	if copyErr != nil {
		if ctx.Err() != nil || errors.Is(copyErr, context.Canceled) {
			m.handleInterrupted(id, a, partPath)
			return
		}
		m.failDownload(id, a, copyErr)
		return
	}
	if closeErr != nil {
		m.failDownload(id, a, closeErr)
		return
	}
	if err := ctx.Err(); err != nil {
		m.handleInterrupted(id, a, partPath)
		return
	}

	m.finishCompleted(id, a, partPath, filePath, done+copied)
}

func clampProgress(p float64) float64 {
	if p < 0 {
		return 0
	}
	if p > 1 {
		return 1
	}
	return p
}

func (m *Manager) updateProgress(id string, a *activeDownload, done, total int64, pct float64, lastSave *time.Time, lastPct *float64, now time.Time) {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.generation.Add(1)
	e := m.jobs[id]
	if e == nil || e.Status != StatusDownloading || a.reason != "" {
		return
	}
	e.DoneBytes = done
	if total > 0 {
		e.TotalBytes = total
	}
	if e.TotalBytes > 0 {
		e.Progress = clampProgress(float64(done) / float64(e.TotalBytes))
	} else {
		e.Progress = 0
	}
	e.UpdatedAt = now.UTC()
	diff := pct - *lastPct
	if diff < 0 {
		diff = -diff
	}
	if now.Sub(*lastSave) >= progressSaveEvery || diff >= progressSaveDelta {
		*lastSave = now
		*lastPct = pct
		m.saveLocked()
	}
}

func (m *Manager) failDownload(id string, a *activeDownload, err error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	e := m.jobs[id]
	if e == nil {
		return
	}
	if a != nil && a.reason != "" {
		return
	}
	if e.Status != StatusDownloading {
		return
	}
	e.Status = StatusFailed
	e.Error = err.Error()
	e.UpdatedAt = time.Now().UTC()
	m.saveLocked()
}

func (m *Manager) handleInterrupted(id string, a *activeDownload, partPath string) {
	m.mu.Lock()
	reason := ""
	if a != nil {
		reason = a.reason
	}
	e := m.jobs[id]
	var status Status
	if e != nil {
		status = e.Status
	}
	closed := m.closed
	m.mu.Unlock()

	if reason == "" {
		switch {
		case e == nil:
			reason = "removed"
		case status == StatusPaused:
			reason = "paused"
		case status == StatusCancelled:
			reason = "cancelled"
		case closed:
			reason = "close"
		default:
			reason = "cancelled"
		}
	}

	switch reason {
	case "paused", "close":
		// Keep the .part file so Resume can continue with Range.
	case "removed":
		_ = os.Remove(partPath)
	default:
		_ = os.Remove(partPath)
		m.mu.Lock()
		if cur := m.jobs[id]; cur != nil && (cur.Status == StatusCancelled || cur.Status == StatusDownloading) {
			if cur.Status == StatusDownloading {
				cur.Status = StatusCancelled
				cur.Error = "cancelled"
			}
			cur.FilePath = ""
			cur.Progress = 0
			cur.TotalBytes = 0
			cur.DoneBytes = 0
			cur.UpdatedAt = time.Now().UTC()
			m.saveLocked()
		}
		m.mu.Unlock()
	}
}

func (m *Manager) finishCompleted(id string, a *activeDownload, partPath, filePath string, size int64) {
	m.mu.Lock()
	e := m.jobs[id]
	if e == nil || e.Status != StatusDownloading || a.reason != "" {
		status := Status("")
		if e != nil {
			status = e.Status
		}
		m.mu.Unlock()
		if e == nil || status == StatusCancelled {
			_ = os.Remove(partPath)
		}
		return
	}
	if err := os.Rename(partPath, filePath); err != nil {
		m.mu.Unlock()
		m.failDownload(id, a, err)
		return
	}
	e.Status = StatusCompleted
	e.Progress = 1
	e.DoneBytes = size
	e.TotalBytes = size
	e.FilePath = filePath
	e.Error = ""
	e.UpdatedAt = time.Now().UTC()
	m.saveLocked()
	m.mu.Unlock()
}

func (m *Manager) changePathExt(id, ext, oldPath string) (string, bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	e, ok := m.jobs[id]
	if !ok {
		return "", false
	}
	if e.FilePath != oldPath {
		return e.FilePath, true
	}
	newPath := m.allocatePathLocked(id, e.Job, ext)
	if newPath == oldPath {
		return oldPath, true
	}
	oldPart := oldPath + ".part"
	newPart := newPath + ".part"
	if sameFileExists(oldPart) {
		if err := os.Rename(oldPart, newPart); err != nil {
			return oldPath, true
		}
	}
	e.FilePath = newPath
	e.UpdatedAt = time.Now().UTC()
	m.saveLocked()
	return newPath, true
}

// parseContentRange parses "bytes start-end/total", "bytes start-end/*" and
// "bytes */total".
func parseContentRange(v string) (start, total int64, ok bool) {
	v = strings.TrimSpace(v)
	lower := strings.ToLower(v)
	if !strings.HasPrefix(lower, "bytes ") {
		return 0, 0, false
	}
	rest := strings.TrimSpace(v[len("bytes "):])
	slash := strings.IndexByte(rest, '/')
	if slash < 0 {
		return 0, 0, false
	}
	rangePart := strings.TrimSpace(rest[:slash])
	totalPart := strings.TrimSpace(rest[slash+1:])
	if totalPart != "*" {
		t, err := strconv.ParseInt(totalPart, 10, 64)
		if err != nil || t < 0 {
			return 0, 0, false
		}
		total = t
	}
	if rangePart == "*" {
		return 0, total, true
	}
	dash := strings.IndexByte(rangePart, '-')
	if dash <= 0 {
		return 0, 0, false
	}
	s, err := strconv.ParseInt(strings.TrimSpace(rangePart[:dash]), 10, 64)
	if err != nil || s < 0 {
		return 0, 0, false
	}
	return s, total, true
}
