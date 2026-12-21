package appcore

import (
	"context"
	"sort"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

func fallbackGenres(songs []subsonic.Song) []subsonic.GenreEntry {
	index := map[string]int{}
	entries := make([]subsonic.GenreEntry, 0)
	for _, song := range songs {
		parts := strings.FieldsFunc(song.Genre, func(r rune) bool {
			return r == ';' || r == ',' || r == '/'
		})
		seen := map[string]bool{}
		for _, raw := range parts {
			name := strings.TrimSpace(raw)
			if name == "" {
				continue
			}
			key := strings.ToLower(name)
			if seen[key] {
				continue
			}
			seen[key] = true
			if i, ok := index[key]; ok {
				entries[i].SongCount++
			} else {
				index[key] = len(entries)
				entries = append(entries, subsonic.GenreEntry{Value: name, SongCount: 1})
			}
		}
	}
	sort.SliceStable(entries, func(i, j int) bool {
		if entries[i].SongCount != entries[j].SongCount {
			return entries[i].SongCount > entries[j].SongCount
		}
		return entries[i].Value < entries[j].Value
	})
	return entries
}

func (a *App) EnsureGenres() {
	a.loadGenres(false)
}

func (a *App) RefreshGenres() {
	a.loadGenres(true)
}

func (a *App) loadGenres(force bool) {
	a.mu.Lock()
	if !force && (a.genresLoaded || a.genresLoading) {
		a.mu.Unlock()
		return
	}
	if force && a.genresLoading {
		// Invalidate the in-flight request and replace it with a fresh one.
	}
	a.genresSeq++
	seq := a.genresSeq
	client := a.client
	offline := a.Cfg.View().OfflineMode
	if client == nil || offline {
		a.genres = fallbackGenres(a.librarySongs)
		a.genresLoaded = true
		a.genresLoading = false
		a.mu.Unlock()
		return
	}
	a.genresLoading = true
	a.mu.Unlock()
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		entries, err := client.GetGenres(ctx)
		a.mu.Lock()
		defer a.mu.Unlock()
		if seq != a.genresSeq {
			return
		}
		a.genresLoading = false
		if err != nil || len(entries) == 0 {
			entries = fallbackGenres(a.librarySongs)
		}
		a.genres = entries
		a.genresLoaded = true
	}()
}

func (a *App) EnsureMusicFolders() {
	a.mu.Lock()
	a.ensureMusicFoldersLocked()
	a.mu.Unlock()
}

func (a *App) ensureMusicFoldersLocked() {
	if a.musicFoldersLoading || a.musicFoldersLoaded {
		return
	}
	a.musicFoldersSeq++
	seq := a.musicFoldersSeq
	client := a.client
	if client == nil || a.Cfg.View().OfflineMode {
		if client == nil {
			a.musicFolders = nil
		}
		a.musicFoldersLoaded = true
		return
	}
	a.musicFoldersLoading = true
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		folders, err := client.GetMusicFolders(ctx)
		a.mu.Lock()
		defer a.mu.Unlock()
		if seq != a.musicFoldersSeq {
			return
		}
		a.musicFoldersLoading = false
		if err != nil {
			a.musicFoldersLoaded = true
			a.appendLogLocked("Could not load music folders: " + err.Error())
			return
		}
		a.musicFolders = folders
		a.musicFoldersLoaded = true
	}()
}

func (a *App) SetSelectedMusicFolders(ids []int) {
	normalized := normalizeFolderIDs(ids)
	_ = a.Cfg.Update(func(c *config.Config) {
		c.SelectedMusicFolderIDs = append([]int(nil), normalized...)
	})
	a.mu.Lock()
	if a.client != nil {
		a.client.SetMusicFolders(normalized)
	}
	a.mu.Unlock()
	a.ClearCache()
	a.mu.Lock()
	a.startPrefetchLocked()
	a.loadHomeLocked()
	a.loadPlaylistsLocked()
	a.mu.Unlock()
}

func (a *App) RunLibraryScan(full bool) {
	a.mu.Lock()
	if a.scan.Scanning {
		a.mu.Unlock()
		return
	}
	if a.Cfg.View().OfflineMode {
		a.scan = LibraryScanState{Scanning: false, Full: full, Error: "offline mode"}
		a.setNoteLocked("Library scan failed: offline mode")
		a.mu.Unlock()
		return
	}
	client := a.client
	if client == nil {
		a.scan = LibraryScanState{Scanning: false, Full: full, Error: errNotConnected.Error()}
		a.mu.Unlock()
		return
	}
	a.scan = LibraryScanState{Scanning: true, Full: full}
	a.appendLogLocked("Library scan started.")
	a.mu.Unlock()

	go a.runLibraryScan(client, full)
}

func (a *App) runLibraryScan(client *subsonic.Client, full bool) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	status, err := client.StartScan(ctx, full)
	cancel()
	if err != nil {
		a.mu.Lock()
		if a.client == client {
			a.scan.Scanning = false
			a.scan.Error = err.Error()
			a.setNoteLocked("Library scan failed: " + err.Error())
		}
		a.mu.Unlock()
		return
	}
	a.mu.Lock()
	if a.client != client {
		a.mu.Unlock()
		return
	}
	a.scan.Count = status.Count
	a.scan.Scanning = status.Scanning
	a.scan.Error = ""
	a.mu.Unlock()

	if status.Scanning {
		completed := false
		deadline := time.Now().Add(600 * time.Second)
		for time.Now().Before(deadline) {
			select {
			case <-a.stopCh:
				return
			case <-time.After(1 * time.Second):
			}
			a.mu.Lock()
			if a.client != client {
				a.mu.Unlock()
				return
			}
			if a.Cfg.View().OfflineMode {
				a.scan.Scanning = false
				a.scan.Error = "offline mode"
				a.setNoteLocked("Library scan stopped: offline mode")
				a.mu.Unlock()
				return
			}
			a.mu.Unlock()

			statusCtx, statusCancel := context.WithTimeout(context.Background(), 15*time.Second)
			current, statusErr := client.GetScanStatus(statusCtx)
			statusCancel()

			a.mu.Lock()
			if a.client != client {
				a.mu.Unlock()
				return
			}
			if statusErr != nil {
				a.scan.Scanning = false
				a.scan.Error = statusErr.Error()
				a.setNoteLocked("Library scan failed: " + statusErr.Error())
				a.mu.Unlock()
				return
			}
			a.scan.Count = current.Count
			a.scan.Scanning = current.Scanning
			a.scan.Error = ""
			if !current.Scanning {
				completed = true
				a.mu.Unlock()
				break
			}
			a.mu.Unlock()
		}
		if !completed {
			a.mu.Lock()
			if a.client == client {
				a.scan.Scanning = false
				if a.scan.Error == "" {
					a.scan.Error = "scan timed out"
				}
				a.setNoteLocked("Library scan timed out.")
				a.mu.Unlock()
				return
			}
			a.mu.Unlock()
			return
		}
	}

	a.ClearCache()
	a.mu.Lock()
	if a.client != client {
		a.mu.Unlock()
		return
	}
	a.scan.Scanning = false
	a.scan.Error = ""
	a.startPrefetchLocked()
	a.loadHomeLocked()
	a.loadPlaylistsLocked()
	a.setNoteLocked("Library scan complete.")
	a.mu.Unlock()
}
