package appcore

import (
	"context"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

const (
	prefetchAlbumsPage = 500
	prefetchSongsPage  = 500
)

// --- Prefetch / library ----

func (a *App) startPrefetchLocked() {
	if a.client == nil {
		return
	}
	if a.Cfg.View().OfflineMode {
		return
	}
	if a.prefetchCancel != nil {
		a.prefetchCancel()
	}
	seq := a.prefetchSeq.Add(1)
	a.prefetchStarted = true
	a.libraryAlbums = nil
	a.libraryArtists = nil
	a.librarySongs = nil
	a.libraryStarred = subsonic.Starred2{}
	a.albumsLoaded = false
	a.songsLoaded = false
	a.artistsLoaded = false
	a.favoritesLoaded = false
	a.mixes = nil
	a.mixesReady = false
	a.genres = nil
	a.genresLoaded = false
	a.genresLoading = false
	a.genresSeq++
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Minute)
	a.prefetchCancel = cancel
	client := a.client
	go a.prefetchLibrary(ctx, seq, client)
}

func (a *App) prefetchLibrary(ctx context.Context, seq uint64, client *subsonic.Client) {
	if ctx.Err() != nil || a.Cfg.View().OfflineMode {
		return
	}
	current := func() bool { return a.prefetchSeq.Load() == seq }

	starred, err := client.GetStarred2(ctx)
	a.mu.Lock()
	if current() {
		if err == nil {
			a.libraryStarred = starred
		}
		a.favoritesLoaded = true
	}
	a.mu.Unlock()

	artists, err := client.GetArtists(ctx, "")
	a.mu.Lock()
	if current() {
		if err == nil {
			a.libraryArtists = artists
		}
		a.artistsLoaded = true
	}
	a.mu.Unlock()

	_, _ = client.GetPlaylists(ctx)

	for offset := 0; ; offset += prefetchAlbumsPage {
		if ctx.Err() != nil {
			break
		}
		albums, err := client.GetAlbumList2(ctx, "alphabeticalByName", prefetchAlbumsPage, offset, "")
		if err != nil {
			break
		}
		if len(albums) > 0 {
			a.mu.Lock()
			if current() {
				// Appending only writes beyond the length published to earlier
				// snapshots, so it stays amortized O(1) without copying the list.
				a.libraryAlbums = append(a.libraryAlbums, albums...)
			}
			a.mu.Unlock()
		}
		if len(albums) < prefetchAlbumsPage {
			break
		}
	}
	a.mu.Lock()
	if current() {
		a.albumsLoaded = true
	}
	a.mu.Unlock()

	for offset := 0; ; offset += prefetchSongsPage {
		if ctx.Err() != nil {
			break
		}
		result, err := client.Search3Offset(ctx, "", 0, 0, prefetchSongsPage, 0, 0, offset)
		if err != nil {
			break
		}
		if len(result.Songs) > 0 {
			a.mu.Lock()
			if current() {
				a.librarySongs = append(a.librarySongs, result.Songs...)
			}
			a.mu.Unlock()
		}
		if len(result.Songs) < prefetchSongsPage {
			break
		}
	}
	a.mu.Lock()
	loaded := current()
	if loaded {
		a.songsLoaded = true
	}
	a.mu.Unlock()

	if loaded && ctx.Err() == nil && !a.Cfg.View().OfflineMode {
		a.EnsureGenres()
		a.EnsureMusicFolders()
	}

	if ctx.Err() != nil || a.Cfg.View().OfflineMode {
		return
	}
	var warm sync.WaitGroup
	for _, shelf := range []struct {
		kind string
		size int
	}{{"newest", 12}, {"recent", 8}, {"frequent", 8}} {
		shelf := shelf
		warm.Add(1)
		go func() {
			defer warm.Done()
			_, _ = client.GetAlbumList2(ctx, shelf.kind, shelf.size, 0, "")
		}()
	}
	warm.Wait()
}

func (a *App) LoadHome() {
	a.mu.Lock()
	a.loadHomeLocked()
	a.mu.Unlock()
}

func (a *App) RefreshHome() {
	a.RefreshServer()
}

// RefreshServer drops cached API responses and reloads the home shelves and
// the whole library index, picking up content added on the server since the
// last scan.
func (a *App) RefreshServer() {
	a.mu.Lock()
	if a.Cfg.View().OfflineMode {
		a.mu.Unlock()
		return
	}
	client := a.client
	a.mu.Unlock()
	if client == nil {
		return
	}
	client.ClearCache()
	a.mu.Lock()
	a.setNoteLocked("Refreshing server...")
	a.startPrefetchLocked()
	a.loadHomeLocked()
	a.mu.Unlock()
}

func (a *App) loadHomeLocked() {
	client := a.client
	if client == nil {
		return
	}
	if a.Cfg.View().OfflineMode {
		a.homeSeq++
		a.home.Loading = false
		if !a.home.Loaded {
			a.home.Error = "offline mode"
		}
		return
	}
	seq := a.homeSeq + 1
	a.homeSeq = seq
	a.home.Loading = true
	a.home.Error = ""
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
		defer cancel()
		var newest, recent, frequent, random []subsonic.Album
		var errNewest, errRandom error
		var wg sync.WaitGroup
		wg.Add(4)
		go func() {
			defer wg.Done()
			newest, errNewest = client.GetAlbumList2(ctx, "newest", 12, 0, "")
		}()
		go func() {
			defer wg.Done()
			recent, _ = client.GetAlbumList2(ctx, "recent", 8, 0, "")
		}()
		go func() {
			defer wg.Done()
			frequent, _ = client.GetAlbumList2(ctx, "frequent", 8, 0, "")
		}()
		go func() {
			defer wg.Done()
			random, errRandom = client.GetAlbumList2(ctx, "random", 12, 0, "")
		}()
		wg.Wait()
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.homeSeq != seq || a.client != client {
			return
		}
		a.home.Loading = false
		a.home.Loaded = true
		if errRandom == nil {
			a.home.Random = random
		}
		if errNewest != nil && len(recent) == 0 && len(frequent) == 0 {
			a.home.Error = errNewest.Error()
			return
		}
		a.home.Newest = newest
		a.home.Recent = recent
		a.home.Frequent = frequent
	}()
}

// --- Playlists ---

func (a *App) loadPlaylistsLocked() {
	client := a.client
	if client == nil || a.playlistsLoading {
		return
	}
	if a.Cfg.View().OfflineMode {
		a.playlistsLoading = false
		if !a.playlistsLoaded {
			a.playlistsError = "offline mode"
		}
		return
	}
	a.playlistsLoading = true
	a.playlistsError = ""
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
		defer cancel()
		playlists, err := client.GetPlaylists(ctx)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.client != client {
			return
		}
		a.playlistsLoading = false
		a.playlistsLoaded = true
		if err != nil {
			a.playlistsError = err.Error()
			return
		}
		a.playlists = playlists
	}()
}

func (a *App) LoadPlaylists() {
	a.mu.Lock()
	a.loadPlaylistsLocked()
	a.mu.Unlock()
}

// --- Search ---

func (a *App) StartSearch(query string) {
	a.mu.Lock()
	a.startSearchLocked(query)
	a.mu.Unlock()
}

func (a *App) startSearchLocked(query string) {
	q := strings.TrimSpace(query)
	a.recordHistoryEntryLocked("search:"+q, func() { a.startSearchLocked(q) })
	a.search.Query = q
	a.route = RouteState{Name: "search", Title: "Search"}
	client := a.client
	if q == "" {
		a.search.Loading = false
		a.search.Loaded = false
		a.search.Error = ""
		a.search.Result = subsonic.SearchResult3{}
		return
	}
	if client == nil {
		a.search.Loading = false
		a.search.Loaded = false
		a.search.Error = "not connected"
		return
	}
	if a.Cfg.View().OfflineMode {
		a.search.Loading = false
		a.search.Loaded = false
		a.search.Error = "offline mode"
		return
	}
	a.search.Loading = true
	a.search.Loaded = false
	a.search.Error = ""
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
		defer cancel()
		result, err := client.Search3(ctx, q, 10, 20, 50)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.client != client || a.search.Query != q {
			return
		}
		a.search.Loading = false
		a.search.Loaded = true
		if err != nil {
			a.search.Error = err.Error()
			return
		}
		a.search.Result = result
	}()
}

// --- Detail pages ---

func albumTitle(a subsonic.Album) string {
	if a.Name != "" {
		return a.Name
	}
	return "Album"
}

func (a *App) OpenAlbum(album subsonic.Album) {
	a.mu.Lock()
	a.openAlbumLocked(album)
	a.mu.Unlock()
}

func (a *App) openAlbumLocked(album subsonic.Album) {
	switch a.route.Name {
	case "search":
		a.detailOrigin = "search"
	case "favorites":
		a.detailOrigin = "favorites"
	case "detail":
	default:
		a.detailOrigin = "albums"
	}
	if a.detailOrigin == "" {
		a.detailOrigin = "albums"
	}
	title := albumTitle(album)
	a.route = RouteState{Name: "detail", Title: title, DetailKind: "album"}
	a.lastDetailReq = detailRequest{kind: "album", album: album}
	seq := a.detailSeq + 1
	a.detailSeq = seq
	a.detail = DetailState{Kind: "album", ID: album.ID, Loading: true}
	client := a.client
	if client == nil {
		a.detail.Loading = false
		a.detail.Error = "not connected"
		return
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
		defer cancel()
		detail, err := client.GetAlbum(ctx, album.ID)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.detailSeq != seq || a.route.Name != "detail" || a.route.DetailKind != "album" {
			return
		}
		if err != nil {
			a.detail.Loading = false
			a.detail.Error = err.Error()
			return
		}
		if detail.ID == "" {
			detail.ID = album.ID
		}
		if detail.Name == "" {
			detail.Name = album.Name
		}
		if detail.Artist == "" {
			detail.Artist = album.Artist
		}
		if detail.Year == 0 {
			detail.Year = album.Year
		}
		if detail.SongCount == 0 {
			detail.SongCount = album.SongCount
		}
		if detail.Duration == 0 {
			detail.Duration = album.Duration
		}
		coverID := detail.CoverArt
		if coverID == "" {
			coverID = detail.ID
		}
		for i := range detail.Songs {
			detail.Songs[i].CoverArt = coverID
			if detail.Songs[i].Album == "" {
				detail.Songs[i].Album = detail.Name
			}
			if detail.Songs[i].AlbumID == "" {
				detail.Songs[i].AlbumID = detail.ID
			}
			if detail.Songs[i].Artist == "" {
				detail.Songs[i].Artist = detail.Artist
			}
		}
		a.detail = DetailState{Kind: "album", ID: album.ID, Album: &detail}
		albumCopy := detail
		origin := a.detailOrigin
		a.recordHistoryEntryLocked("album:"+albumCopy.ID, func() {
			a.detailSeq++
			a.detailOrigin = origin
			a.detail = DetailState{Kind: "album", ID: albumCopy.ID, Album: &albumCopy}
			a.route = RouteState{Name: "detail", Title: albumTitle(albumCopy.Album), DetailKind: "album"}
		})
	}()
}

func (a *App) OpenArtist(artist subsonic.Artist) {
	a.mu.Lock()
	a.openArtistLocked(artist)
	a.mu.Unlock()
}

func (a *App) openArtistLocked(artist subsonic.Artist) {
	if a.route.Name != "detail" {
		a.detailOrigin = "artists"
	}
	name := artist.Name
	if name == "" {
		name = "Unknown artist"
	}
	a.route = RouteState{Name: "detail", Title: name, DetailKind: "artist"}
	a.lastDetailReq = detailRequest{kind: "artist", artist: artist}
	seq := a.detailSeq + 1
	a.detailSeq = seq
	a.detail = DetailState{Kind: "artist", ID: artist.ID, Loading: true}
	client := a.client
	if client == nil {
		a.detail.Loading = false
		a.detail.Error = "not connected"
		return
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
		defer cancel()
		full, err := client.GetArtist(ctx, artist.ID)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.detailSeq != seq || a.route.Name != "detail" || a.route.DetailKind != "artist" {
			return
		}
		if err != nil {
			a.detail.Loading = false
			a.detail.Error = err.Error()
			return
		}
		if full.ID == "" {
			full.ID = artist.ID
		}
		if full.Name == "" {
			full.Name = artist.Name
		}
		if full.CoverArt == "" {
			full.CoverArt = artist.CoverArt
		}
		a.detail = DetailState{Kind: "artist", ID: artist.ID, Artist: &full}
		artistCopy := full
		origin := a.detailOrigin
		a.recordHistoryEntryLocked("artist:"+artistCopy.ID, func() {
			a.detailSeq++
			a.detailOrigin = origin
			a.detail = DetailState{Kind: "artist", ID: artistCopy.ID, Artist: &artistCopy}
			a.route = RouteState{Name: "detail", Title: artistCopy.Name, DetailKind: "artist"}
		})
	}()
}

func (a *App) OpenPlaylist(playlist subsonic.Playlist) {
	a.mu.Lock()
	a.openPlaylistLocked(playlist)
	a.mu.Unlock()
}

func (a *App) openPlaylistLocked(playlist subsonic.Playlist) {
	a.detailOrigin = "playlists"
	a.route = RouteState{Name: "detail", Title: playlist.Name, DetailKind: "playlist"}
	a.lastDetailReq = detailRequest{kind: "playlist", playlist: playlist}
	seq := a.detailSeq + 1
	a.detailSeq = seq
	a.detail = DetailState{Kind: "playlist", ID: playlist.ID, Loading: true}
	client := a.client
	if client == nil {
		a.detail.Loading = false
		a.detail.Error = "not connected"
		return
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
		defer cancel()
		detail, err := client.GetPlaylist(ctx, playlist.ID)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.detailSeq != seq || a.route.Name != "detail" || a.route.DetailKind != "playlist" {
			return
		}
		if err != nil {
			a.detail.Loading = false
			a.detail.Error = err.Error()
			return
		}
		if detail.ID == "" {
			detail.ID = playlist.ID
		}
		if detail.Name == "" {
			detail.Name = playlist.Name
		}
		a.detail = DetailState{Kind: "playlist", ID: playlist.ID, Playlist: &detail}
		playlistCopy := detail
		a.recordHistoryEntryLocked("playlist:"+playlistCopy.ID, func() {
			a.detailSeq++
			a.detailOrigin = "playlists"
			a.detail = DetailState{Kind: "playlist", ID: playlistCopy.ID, Playlist: &playlistCopy}
			a.route = RouteState{Name: "detail", Title: playlistCopy.Name, DetailKind: "playlist"}
		})
	}()
}

func (a *App) RetryDetail() {
	a.mu.Lock()
	defer a.mu.Unlock()
	req := a.lastDetailReq
	switch req.kind {
	case "album":
		a.openAlbumLocked(req.album)
	case "artist":
		a.openArtistLocked(req.artist)
	case "playlist":
		a.openPlaylistLocked(req.playlist)
	}
}

func (a *App) BackFromDetail() {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.historyIndex > 0 {
		target := a.historyIndex - 1
		a.historyIndex = target
		entry := a.history[target]
		a.suppressHistory = true
		defer func() { a.suppressHistory = false }()
		if entry.restore != nil {
			entry.restore()
		}
		return
	}
	target := a.detailOrigin
	switch target {
	case "search", "favorites", "artists", "playlists":
	default:
		target = "albums"
	}
	a.route = RouteState{Name: target, Title: titleCaseRoute(target)}
}

func titleCaseRoute(route string) string {
	switch route {
	case "search":
		return "Search"
	case "favorites":
		return "Favorites"
	case "artists":
		return "Artists"
	case "playlists":
		return "Playlists"
	default:
		return "Albums"
	}
}

// --- Search suggestions (framework-neutral) ---

type Suggestion struct {
	Text   string
	Kind   string
	Type   string
	Score  int
	Song   subsonic.Song
	Album  subsonic.Album
	Artist subsonic.Artist
}

func SuggestionScore(text, needle string) int {
	lower := strings.ToLower(strings.TrimSpace(text))
	if lower == "" {
		return 0
	}
	if lower == needle {
		return 100
	}
	if strings.HasPrefix(lower, needle) {
		return 85
	}
	for _, field := range strings.Fields(lower) {
		if strings.HasPrefix(field, needle) {
			return 70
		}
	}
	if strings.Contains(lower, needle) {
		return 45
	}
	return 0
}

// BuildSuggestions computes up to limit suggestions from the in-memory library.
func BuildSuggestions(query string, artists []subsonic.Artist, albums []subsonic.Album, songs []subsonic.Song, limit int) []Suggestion {
	needle := strings.ToLower(strings.TrimSpace(query))
	if needle == "" {
		return nil
	}
	var candidates []Suggestion
	add := func(text, kind, typ string, song subsonic.Song, album subsonic.Album, artist subsonic.Artist) {
		if score := SuggestionScore(text, needle); score > 0 {
			candidates = append(candidates, Suggestion{
				Text: text, Kind: kind, Type: typ, Score: score,
				Song: song, Album: album, Artist: artist,
			})
		}
	}
	for _, artist := range artists {
		add(artist.Name, "Artist", "artist", subsonic.Song{}, subsonic.Album{}, artist)
	}
	for _, album := range albums {
		add(album.Name, "Album", "album", subsonic.Song{}, album, subsonic.Artist{})
	}
	for _, song := range songs {
		add(song.Title, "Song", "song", song, subsonic.Album{}, subsonic.Artist{})
	}
	sort.SliceStable(candidates, func(i, j int) bool {
		if candidates[i].Score != candidates[j].Score {
			return candidates[i].Score > candidates[j].Score
		}
		li, lj := len(candidates[i].Text), len(candidates[j].Text)
		if li != lj {
			return li < lj
		}
		return strings.ToLower(candidates[i].Text) < strings.ToLower(candidates[j].Text)
	})
	seen := map[string]bool{}
	result := make([]Suggestion, 0, limit)
	for _, candidate := range candidates {
		key := strings.ToLower(strings.TrimSpace(candidate.Text))
		if key == "" || seen[key] {
			continue
		}
		seen[key] = true
		result = append(result, candidate)
		if len(result) >= limit {
			break
		}
	}
	return result
}

func (a *App) Suggestions(query string) []Suggestion {
	a.mu.Lock()
	artists := a.libraryArtists
	albums := a.libraryAlbums
	songs := a.librarySongs
	a.mu.Unlock()
	return BuildSuggestions(query, artists, albums, songs, 5)
}

// PlayAlbumFromSearch loads an album and plays it.
func (a *App) PlayAlbumByID(id string) {
	a.mu.Lock()
	client := a.client
	a.mu.Unlock()
	if client == nil || id == "" {
		return
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		detail, err := client.GetAlbum(ctx, id)
		a.mu.Lock()
		defer a.mu.Unlock()
		if err != nil {
			a.setNoteLocked("Playback error: " + err.Error())
			return
		}
		if len(detail.Songs) == 0 {
			a.setNoteLocked("This album has no songs.")
			return
		}
		a.playListLocked(detail.Songs, 0, false)
	}()
}

// PlayPlaylistByID loads a playlist and plays its tracks from the start.
func (a *App) PlayPlaylistByID(id string) {
	a.mu.Lock()
	client := a.client
	a.mu.Unlock()
	if client == nil || id == "" {
		return
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		detail, err := client.GetPlaylist(ctx, id)
		a.mu.Lock()
		defer a.mu.Unlock()
		if err != nil {
			a.setNoteLocked("Playback error: " + err.Error())
			return
		}
		if len(detail.Entries) == 0 {
			a.setNoteLocked("This playlist has no songs.")
			return
		}
		a.playListLocked(detail.Entries, 0, false)
	}()
}

func (a *App) PlayArtistSongs(artist subsonic.Artist) {
	a.mu.Lock()
	client := a.client
	a.mu.Unlock()
	if client == nil || strings.TrimSpace(artist.Name) == "" {
		return
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		result, err := client.Search3(ctx, artist.Name, 0, 0, 50)
		a.mu.Lock()
		defer a.mu.Unlock()
		if err != nil {
			a.setNoteLocked("Playback error: " + err.Error())
			return
		}
		songs := make([]subsonic.Song, 0, len(result.Songs))
		for _, song := range result.Songs {
			if song.ArtistID == artist.ID || strings.EqualFold(song.Artist, artist.Name) {
				songs = append(songs, song)
			}
		}
		if len(songs) == 0 {
			songs = result.Songs
		}
		if len(songs) == 0 {
			a.setNoteLocked("No songs found.")
			return
		}
		a.playListLocked(songs, 0, false)
	}()
}

// PlaySuggestion starts playback for an inline search suggestion.
func (a *App) PlaySuggestion(s Suggestion) {
	switch s.Type {
	case "song":
		a.PlayList([]subsonic.Song{s.Song}, 0, false)
	case "album":
		a.PlayAlbumByID(s.Album.ID)
	case "artist":
		a.PlayArtistSongs(s.Artist)
	}
}

// OpenSuggestion navigates to the page for the suggested item instead of
// starting playback. Songs open the album they belong to (or their artist when
// the server did not send an album id).
func (a *App) OpenSuggestion(s Suggestion) {
	switch s.Type {
	case "song":
		a.OpenSong(s.Song)
	case "album":
		a.OpenAlbum(s.Album)
	case "artist":
		a.OpenArtist(s.Artist)
	}
}

// OpenSong opens the page for a search result song: its album when known,
// otherwise its artist. It never starts playback.
func (a *App) OpenSong(song subsonic.Song) {
	if song.AlbumID != "" {
		a.GoToAlbum(song)
		return
	}
	if song.ArtistID != "" {
		a.GoToArtist(song)
		return
	}
	a.SetNote("Album information is unavailable.")
}
