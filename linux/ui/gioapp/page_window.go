package gioapp

import (
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

// pageCoverWindow tracks the covers kept in memory for one paged shelf/tab.
// Only the previous, current and next pages are retained; older pages are
// evicted from the in-memory image cache.
type pageCoverWindow struct {
	total     int
	perPage   int
	page      int
	coverSize int
	ids       map[string]bool
	paths     map[string]string
	lastFrame uint64
	lastRetry time.Time
	lastTouch time.Time
}

func pageWindowBounds(total, perPage, page int) (firstPage, lastPage int) {
	if total <= 0 || perPage <= 0 {
		return 0, -1
	}
	totalPages := (total + perPage - 1) / perPage
	if page < 0 {
		page = 0
	}
	if page >= totalPages {
		page = totalPages - 1
	}
	firstPage = page - 1
	if firstPage < 0 {
		firstPage = 0
	}
	lastPage = page + 1
	if lastPage >= totalPages {
		lastPage = totalPages - 1
	}
	return firstPage, lastPage
}

func (u *UI) applyPageCoverWindow(key string, total, perPage, page, coverSize int, coverIDAt func(int) string) {
	if u == nil || u.core == nil || total <= 0 || perPage <= 0 || coverIDAt == nil {
		u.dropPageCoverWindow(key)
		return
	}
	if u.pageWindows == nil {
		u.pageWindows = map[string]*pageCoverWindow{}
	}
	win := u.pageWindows[key]
	changed := win == nil || win.total != total || win.perPage != perPage || win.page != page || win.coverSize != coverSize
	if win == nil {
		win = &pageCoverWindow{ids: map[string]bool{}, paths: map[string]string{}}
		u.pageWindows[key] = win
	}
	win.lastFrame = u.frameID
	now := time.Now()
	if changed {
		newIDs := map[string]bool{}
		firstPage, lastPage := pageWindowBounds(total, perPage, page)
		for p := firstPage; p <= lastPage; p++ {
			start := p * perPage
			end := minInt(total, start+perPage)
			for i := start; i < end; i++ {
				id := strings.TrimSpace(coverIDAt(i))
				if id != "" {
					newIDs[id] = true
				}
			}
		}
		newPaths := map[string]string{}
		if win.coverSize == coverSize {
			for id, path := range win.paths {
				if newIDs[id] && path != "" {
					newPaths[id] = path
				}
			}
		}
		// Release cover data for IDs that left the 3-page window (or whose
		// requested size changed) unless another active window still needs it.
		for id, path := range win.paths {
			if path == "" || newPaths[id] == path {
				continue
			}
			u.releaseCoverPathIfUnused(path, key)
		}
		win.total = total
		win.perPage = perPage
		win.page = page
		win.coverSize = coverSize
		win.ids = newIDs
		win.paths = newPaths
		win.lastRetry = time.Time{}
		win.lastTouch = time.Time{}
	}
	// Retry pending downloads immediately when a download callback arrived,
	// otherwise at most a few times per second while something is missing.
	retry := changed || u.coverRefresh || win.lastRetry.IsZero() || now.Sub(win.lastRetry) >= 250*time.Millisecond
	if retry {
		for id := range win.ids {
			if _, ok := win.paths[id]; ok {
				continue
			}
			path := u.core.CoverPath(id, win.coverSize)
			if path != "" {
				win.paths[id] = path
				if u.images != nil {
					u.images.cover(path)
				}
			}
		}
		win.lastRetry = now
	}
	// Keep decoded covers inside this window warm in the LRU while other
	// shelves are decoding or paging.
	if win.lastTouch.IsZero() || now.Sub(win.lastTouch) >= 500*time.Millisecond {
		if u.images != nil {
			for _, path := range win.paths {
				u.images.touchCover(path)
			}
		}
		win.lastTouch = now
	}
}

func (u *UI) releaseCoverPathIfUnused(path, exceptKey string) {
	if u == nil || path == "" {
		return
	}
	for key, win := range u.pageWindows {
		if key == exceptKey || win == nil {
			continue
		}
		for _, p := range win.paths {
			if p == path {
				return
			}
		}
	}
	if u.images != nil {
		u.images.evictCover(path)
	}
}

func (u *UI) dropPageCoverWindow(key string) {
	win := u.pageWindows[key]
	if win == nil {
		return
	}
	delete(u.pageWindows, key)
	for _, path := range win.paths {
		u.releaseCoverPathIfUnused(path, key)
	}
}

func (u *UI) prunePageCoverWindows() {
	for key, win := range u.pageWindows {
		if win == nil || win.lastFrame != u.frameID {
			u.dropPageCoverWindow(key)
		}
	}
}

func (u *UI) applyHomeAlbumWindow(key string, albums []subsonic.Album, page, perPage, coverSize int) {
	u.applyPageCoverWindow(key, len(albums), perPage, page, coverSize, func(i int) string {
		return appcore.CoverIDForAlbum(albums[i])
	})
}

func (u *UI) applyHomeArtistWindow(key string, artists []subsonic.Artist, page, perPage, coverSize int) {
	u.applyPageCoverWindow(key, len(artists), perPage, page, coverSize, func(i int) string {
		return artists[i].CoverArt
	})
}

func (u *UI) applyHomeSongWindow(key string, songs []subsonic.Song, page, perPage, coverSize int) {
	u.applyPageCoverWindow(key, len(songs), perPage, page, coverSize, func(i int) string {
		return appcore.CoverIDForSong(songs[i])
	})
}
