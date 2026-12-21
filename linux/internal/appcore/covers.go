package appcore

import (
	"context"
	"fmt"
	"hash/fnv"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

func CoverFileName(coverID string, size int) string {
	h := fnv.New32a()
	_, _ = h.Write([]byte(coverID))
	return fmt.Sprintf("%x_%d.img", h.Sum32(), size)
}

// CoverPath returns the cached cover file path if it exists, otherwise
// schedules an asynchronous download and returns "".
// SetCoverReadyCallback registers a function invoked when an asynchronous
// cover download finishes, so the UI can refresh placeholders promptly.
func (a *App) SetCoverReadyCallback(fn func()) {
	if a == nil {
		return
	}
	a.mu.Lock()
	a.coverReady = fn
	a.mu.Unlock()
}

func (a *App) notifyCoverReady() {
	a.mu.Lock()
	fn := a.coverReady
	a.mu.Unlock()
	if fn != nil {
		fn()
	}
}

func (a *App) CoverPath(coverID string, size int) string {
	if coverID == "" {
		return ""
	}
	trimmed := strings.TrimSpace(coverID)
	remoteURL := strings.HasPrefix(strings.ToLower(trimmed), "https://") ||
		strings.HasPrefix(strings.ToLower(trimmed), "http://")
	a.mu.Lock()
	client := a.client
	paths := a.Paths
	path := filepath.Join(paths.CoverDir, CoverFileName(coverID, size))
	if a.coverInFlight == nil {
		a.coverInFlight = map[string]bool{}
	}
	a.mu.Unlock()

	if info, err := os.Stat(path); err == nil && info.Size() > 0 {
		return path
	}
	if !remoteURL && client == nil {
		return ""
	}
	key := fmt.Sprintf("%s|%d", coverID, size)
	a.mu.Lock()
	if a.coverInFlight[key] {
		a.mu.Unlock()
		return ""
	}
	a.coverInFlight[key] = true
	a.mu.Unlock()
	if remoteURL {
		go a.fetchRemoteCover(trimmed, path, key)
	} else {
		go a.fetchCover(client, coverID, size, path, key)
	}
	return ""
}

func (a *App) fetchCover(client *subsonic.Client, coverID string, size int, path, key string) {
	ready := false
	defer func() {
		a.mu.Lock()
		delete(a.coverInFlight, key)
		a.mu.Unlock()
		if ready {
			a.notifyCoverReady()
		}
	}()
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	coverURL, err := client.CoverArtURL(coverID, size)
	if err != nil {
		return
	}
	data, contentType, err := client.GetBytes(ctx, coverURL)
	if err != nil || len(data) == 0 || !strings.HasPrefix(contentType, "image/") {
		return
	}
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return
	}
	tmp, err := os.CreateTemp(dir, ".cover-*")
	if err != nil {
		return
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return
	}
	if err := tmp.Close(); err != nil {
		return
	}
	if err := os.Rename(tmpName, path); err != nil {
		return
	}
	ready = true
}

var remoteCoverHTTPClient = &http.Client{Timeout: 15 * time.Second}

func writeCoverFile(path string, data []byte) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".cover-*")
	if err != nil {
		return err
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmpName, path)
}

// fetchRemoteCover caches a catalogue cover URL (for example Deezer artwork)
// beside the server's covers, without sending the server's auth headers.
func (a *App) fetchRemoteCover(rawURL, path, key string) {
	ready := false
	defer func() {
		a.mu.Lock()
		delete(a.coverInFlight, key)
		a.mu.Unlock()
		if ready {
			a.notifyCoverReady()
		}
	}()
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, rawURL, nil)
	if err != nil {
		return
	}
	resp, err := remoteCoverHTTPClient.Do(req)
	if err != nil {
		return
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return
	}
	if ct := strings.ToLower(strings.TrimSpace(resp.Header.Get("Content-Type"))); ct != "" && !strings.HasPrefix(ct, "image/") {
		return
	}
	data, err := io.ReadAll(io.LimitReader(resp.Body, 24<<20))
	if err != nil || len(data) == 0 {
		return
	}
	if writeCoverFile(path, data) == nil {
		ready = true
	}
}

// CoverPathForSong resolves a song's cover ID, falling back to album/track IDs.
func CoverIDForSong(song subsonic.Song) string {
	if song.CoverArt != "" {
		return song.CoverArt
	}
	if song.AlbumID != "" {
		return song.AlbumID
	}
	return song.ID
}

func CoverIDForAlbum(album subsonic.Album) string {
	if album.CoverArt != "" {
		return album.CoverArt
	}
	return album.ID
}
