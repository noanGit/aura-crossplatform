package appcore

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"hash/fnv"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

// RadarState is the release radar currently shown by the UI.
type RadarState struct {
	Loading      bool
	Loaded       bool
	Error        string
	Releases     []RadarRelease
	InLibrary    map[string][]subsonic.Song
	Lacking      map[string]int
	FetchedAt    time.Time
	MatchedAt    time.Time
	TrackLists   map[string][]RadarTrack
	TrackLoading map[string]bool
	TrackErrors  map[string]string
	Unfollowed   []subsonic.ArtistRef
}

type radarTrackCache struct {
	Tracks  []RadarTrack
	Fetched time.Time
}

type radarStoreFile struct {
	Version    int                        `json:"version"`
	ServerID   string                     `json:"server_id,omitempty"`
	Loaded     bool                       `json:"loaded"`
	Releases   []RadarRelease             `json:"releases,omitempty"`
	FetchedAt  time.Time                  `json:"fetched_at,omitempty"`
	MatchedAt  time.Time                  `json:"matched_at,omitempty"`
	InLibrary  map[string][]subsonic.Song `json:"in_library,omitempty"`
	Lacking    map[string]int             `json:"lacking,omitempty"`
	Hidden     []string                   `json:"hidden,omitempty"`
	Unfollowed []subsonic.ArtistRef       `json:"unfollowed,omitempty"`
}

type radarBuildOptions struct {
	now        time.Time
	previous   []RadarRelease
	hidden     map[string]bool
	unfollowed []subsonic.ArtistRef
}

type radarBuildResult struct {
	releases  []RadarRelease
	inLibrary map[string][]subsonic.Song
	lacking   map[string]int
	tracks    map[string]radarTrackCache
	fetchedAt time.Time
	matchedAt time.Time
}

const (
	radarLibraryAge   = 15 * time.Minute
	radarCatalogueAge = 20 * time.Hour
	radarPreviewAge   = 10 * time.Minute
)

func cloneRadarReleases(in []RadarRelease) []RadarRelease {
	if len(in) == 0 {
		return nil
	}
	out := make([]RadarRelease, len(in))
	for i, rel := range in {
		out[i] = rel
		if len(rel.Credits) > 0 {
			out[i].Credits = append([]string(nil), rel.Credits...)
		}
	}
	return out
}

func cloneSubsonicSongs(in []subsonic.Song) []subsonic.Song {
	if len(in) == 0 {
		return nil
	}
	out := make([]subsonic.Song, len(in))
	copy(out, in)
	return out
}

func cloneRadarTracks(in []RadarTrack) []RadarTrack {
	if len(in) == 0 {
		return nil
	}
	out := make([]RadarTrack, len(in))
	copy(out, in)
	return out
}

func cloneRadarSongsMap(in map[string][]subsonic.Song) map[string][]subsonic.Song {
	if len(in) == 0 {
		return nil
	}
	out := make(map[string][]subsonic.Song, len(in))
	for k, v := range in {
		out[k] = cloneSubsonicSongs(v)
	}
	return out
}

func cloneIntMap(in map[string]int) map[string]int {
	if len(in) == 0 {
		return nil
	}
	out := make(map[string]int, len(in))
	for k, v := range in {
		out[k] = v
	}
	return out
}

func cloneBoolMap(in map[string]bool) map[string]bool {
	if len(in) == 0 {
		return nil
	}
	out := make(map[string]bool, len(in))
	for k, v := range in {
		out[k] = v
	}
	return out
}

func cloneStringMap(in map[string]string) map[string]string {
	if len(in) == 0 {
		return nil
	}
	out := make(map[string]string, len(in))
	for k, v := range in {
		out[k] = v
	}
	return out
}

func radarArtistUnfollowed(artist subsonic.ArtistRef, unfollowed []subsonic.ArtistRef) bool {
	ids, names := radarUnfollowedSets(unfollowed)
	if ids[strings.TrimSpace(artist.ID)] {
		return true
	}
	key := radarNameKey(artist.Name)
	return key != "" && names[key]
}

func (a *App) radarStateSnapshotLocked() RadarState {
	state := RadarState{
		Loading:    a.radar.Loading,
		Loaded:     a.radar.Loaded,
		Error:      a.radar.Error,
		FetchedAt:  a.radar.FetchedAt,
		MatchedAt:  a.radar.MatchedAt,
		Unfollowed: a.radarUnfollowed,
	}
	// Only the Radar page and Settings consume releases, library matches and
	// cached track lists. Skip cloning them on every unrelated frame.
	if a.route.Name != "radar" && a.route.Name != "settings" {
		return state
	}
	state.Releases = cloneRadarReleases(a.radar.Releases)
	state.InLibrary = cloneRadarSongsMap(a.radar.InLibrary)
	state.Lacking = cloneIntMap(a.radar.Lacking)
	state.TrackLoading = cloneBoolMap(a.radarTrackLoading)
	state.TrackErrors = cloneStringMap(a.radarTrackErrors)
	if len(a.radarTracks) > 0 && len(a.radar.Releases) > 0 {
		known := make(map[string]bool, len(a.radar.Releases))
		for _, rel := range a.radar.Releases {
			known[rel.ID] = true
		}
		state.TrackLists = make(map[string][]RadarTrack, len(a.radarTracks))
		for id, cache := range a.radarTracks {
			if !known[id] || len(cache.Tracks) == 0 {
				continue
			}
			state.TrackLists[id] = cloneRadarTracks(cache.Tracks)
		}
		if len(state.TrackLists) == 0 {
			state.TrackLists = nil
		}
	}
	return state
}

func (a *App) radarStorePathLocked() string {
	serverID := strings.TrimSpace(a.server.ID)
	if serverID == "" {
		serverID = "default"
	}
	h := fnv.New32a()
	_, _ = h.Write([]byte(serverID))
	return filepath.Join(a.Paths.DataDir, fmt.Sprintf("radar-%08x.json", h.Sum32()))
}

func (a *App) loadRadarStoreLocked() {
	a.radarSeq++
	a.radar = RadarState{}
	a.radarHidden = map[string]bool{}
	a.radarUnfollowed = nil
	a.radarTracks = map[string]radarTrackCache{}
	a.radarTrackLoading = map[string]bool{}
	a.radarTrackErrors = map[string]string{}
	if strings.TrimSpace(a.Paths.DataDir) == "" {
		return
	}
	data, err := os.ReadFile(a.radarStorePathLocked())
	if err != nil {
		return
	}
	var stored radarStoreFile
	if err := json.Unmarshal(data, &stored); err != nil {
		return
	}
	a.radar = RadarState{
		Loaded:    stored.Loaded || len(stored.Releases) > 0 || !stored.MatchedAt.IsZero(),
		Releases:  cloneRadarReleases(stored.Releases),
		InLibrary: stored.InLibrary,
		Lacking:   stored.Lacking,
		FetchedAt: stored.FetchedAt,
		MatchedAt: stored.MatchedAt,
	}
	for _, id := range stored.Hidden {
		if id != "" {
			a.radarHidden[id] = true
		}
	}
	a.radarUnfollowed = append([]subsonic.ArtistRef(nil), stored.Unfollowed...)
}

func (a *App) persistRadarLocked() {
	if strings.TrimSpace(a.Paths.DataDir) == "" {
		return
	}
	hidden := make([]string, 0, len(a.radarHidden))
	for id, on := range a.radarHidden {
		if on && id != "" {
			hidden = append(hidden, id)
		}
	}
	sort.Strings(hidden)
	stored := radarStoreFile{
		Version:    1,
		ServerID:   a.server.ID,
		Loaded:     a.radar.Loaded,
		Releases:   cloneRadarReleases(a.radar.Releases),
		FetchedAt:  a.radar.FetchedAt,
		MatchedAt:  a.radar.MatchedAt,
		InLibrary:  cloneRadarSongsMap(a.radar.InLibrary),
		Lacking:    cloneIntMap(a.radar.Lacking),
		Hidden:     hidden,
		Unfollowed: append([]subsonic.ArtistRef(nil), a.radarUnfollowed...),
	}
	data, err := json.MarshalIndent(stored, "", "  ")
	if err != nil {
		a.appendLogLocked("Could not save Radar: " + err.Error())
		return
	}
	dir := filepath.Dir(a.radarStorePathLocked())
	if err := os.MkdirAll(dir, 0o700); err != nil {
		a.appendLogLocked("Could not save Radar: " + err.Error())
		return
	}
	tmp, err := os.CreateTemp(dir, ".radar-*")
	if err != nil {
		a.appendLogLocked("Could not save Radar: " + err.Error())
		return
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)
	if err := tmp.Chmod(0o600); err != nil {
		tmp.Close()
		a.appendLogLocked("Could not save Radar: " + err.Error())
		return
	}
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		a.appendLogLocked("Could not save Radar: " + err.Error())
		return
	}
	if err := tmp.Close(); err != nil {
		a.appendLogLocked("Could not save Radar: " + err.Error())
		return
	}
	if err := os.Rename(tmpName, a.radarStorePathLocked()); err != nil {
		a.appendLogLocked("Could not save Radar: " + err.Error())
	}
}

func (a *App) radarNeedsRefreshLocked(force bool) bool {
	if force || !a.radar.Loaded {
		return true
	}
	now := a.nowTime()
	if a.radar.MatchedAt.IsZero() || now.Sub(a.radar.MatchedAt) > radarLibraryAge {
		return true
	}
	if a.radar.FetchedAt.IsZero() || now.Sub(a.radar.FetchedAt) > radarCatalogueAge {
		return true
	}
	return false
}

func (a *App) loadRadarLocked(force bool) {
	cfg := a.Cfg.View()
	if !cfg.RadarEnabled {
		a.radar.Loading = false
		return
	}
	if a.radar.Loading || !a.radarNeedsRefreshLocked(force) {
		return
	}
	if cfg.OfflineMode {
		a.radar.Loading = false
		if len(a.radar.Releases) == 0 {
			a.radar.Error = "offline mode"
		}
		return
	}
	client := a.client
	if client == nil {
		a.radar.Loading = false
		a.radar.Error = "not connected"
		return
	}
	catalog := a.radarCatalog
	if catalog == nil {
		catalog = newRadarCatalogClient()
		a.radarCatalog = catalog
	}
	now := a.nowTime()
	serverID := a.server.ID
	opts := radarBuildOptions{
		now:        now,
		previous:   cloneRadarReleases(a.radar.Releases),
		hidden:     cloneBoolMap(a.radarHidden),
		unfollowed: append([]subsonic.ArtistRef(nil), a.radarUnfollowed...),
	}
	a.radarSeq++
	seq := a.radarSeq
	a.radar.Loading = true
	a.radar.Error = ""
	a.appendLogLocked("Radar: refreshing...")
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
		defer cancel()
		result, err := buildRadar(ctx, client, catalog, opts)

		a.mu.Lock()
		defer a.mu.Unlock()
		if seq != a.radarSeq || a.client != client {
			return
		}
		if serverID != "" && a.server.ID != "" && serverID != a.server.ID {
			return
		}
		if !a.Cfg.View().RadarEnabled {
			a.radar.Loading = false
			return
		}
		a.radar.Loading = false
		if err != nil {
			a.radar.Error = err.Error()
			a.appendLogLocked("Radar: " + err.Error())
			return
		}
		releases := make([]RadarRelease, 0, len(result.releases))
		inLibrary := map[string][]subsonic.Song{}
		lacking := map[string]int{}
		for _, release := range result.releases {
			if a.radarHidden[release.ID] || radarArtistUnfollowed(release.Artist, a.radarUnfollowed) {
				continue
			}
			releases = append(releases, release)
			if songs, ok := result.inLibrary[release.ID]; ok {
				inLibrary[release.ID] = cloneSubsonicSongs(songs)
			}
			if count, ok := result.lacking[release.ID]; ok {
				lacking[release.ID] = count
			}
		}
		a.radar.Releases = releases
		a.radar.InLibrary = inLibrary
		a.radar.Lacking = lacking
		a.radar.FetchedAt = result.fetchedAt
		a.radar.MatchedAt = result.matchedAt
		a.radar.Loaded = true
		a.radar.Error = ""

		nextTracks := map[string]radarTrackCache{}
		for _, release := range releases {
			if cache, ok := result.tracks[release.ID]; ok && len(cache.Tracks) > 0 {
				nextTracks[release.ID] = cache
				continue
			}
			if cache, ok := a.radarTracks[release.ID]; ok {
				nextTracks[release.ID] = cache
			}
		}
		a.radarTracks = nextTracks
		a.radarTrackLoading = map[string]bool{}
		a.radarTrackErrors = map[string]string{}
		a.persistRadarLocked()
		a.appendLogLocked(fmt.Sprintf("Radar: %d releases, %d on the server (%d in part)",
			len(releases), len(inLibrary), len(lacking)))
	}()
}

// RefreshRadar reloads the release radar from the server and Deezer now.
func (a *App) RefreshRadar() {
	a.mu.Lock()
	if a.client != nil && !a.Cfg.View().OfflineMode {
		a.client.ClearCache()
	}
	a.loadRadarLocked(true)
	a.mu.Unlock()
}

type radarArtistAlbumsResult struct {
	albums []radarAlbum
	err    error
}

func radarDiscography(ctx context.Context, catalog *radarCatalogClient, name string) ([]radarAlbum, error) {
	artistID, found, err := catalog.artistID(ctx, name)
	if err != nil {
		return nil, err
	}
	if !found {
		return []radarAlbum{}, nil
	}
	return catalog.albums(ctx, artistID)
}

func buildRadar(ctx context.Context, client *subsonic.Client, catalog *radarCatalogClient, opts radarBuildOptions) (radarBuildResult, error) {
	result := radarBuildResult{
		inLibrary: map[string][]subsonic.Song{},
		lacking:   map[string]int{},
		tracks:    map[string]radarTrackCache{},
		fetchedAt: opts.now,
		matchedAt: opts.now,
	}
	if client == nil {
		return result, errors.New("not connected")
	}
	if catalog == nil {
		return result, errors.New("Deezer couldn't be reached")
	}
	frequent, err := client.GetAlbumList2(ctx, "frequent", 500, 0, "")
	if err != nil {
		return result, fmt.Errorf("could not load artists: %w", err)
	}
	starred, _ := client.GetStarred2(ctx)
	artists := radarSelectArtists(frequent, starred.Artists, opts.unfollowed, radarArtistLimit, radarPlayedFloor)
	start, end := radarWindowRange(opts.now, radarWindowDays)

	previousByArtist := map[string][]RadarRelease{}
	for _, release := range opts.previous {
		if release.Released == "" || release.Released < start || release.Released > end {
			continue
		}
		if opts.hidden[release.ID] {
			continue
		}
		previousByArtist[release.Artist.ID] = append(previousByArtist[release.Artist.ID], release)
	}

	results := make([]radarArtistAlbumsResult, len(artists))
	if len(artists) > 0 {
		workers := 4
		if workers > len(artists) {
			workers = len(artists)
		}
		jobs := make(chan int)
		var wg sync.WaitGroup
		for w := 0; w < workers; w++ {
			wg.Add(1)
			go func() {
				defer wg.Done()
				for idx := range jobs {
					artist := artists[idx]
					albums, err := radarDiscography(ctx, catalog, artist.Name)
					results[idx] = radarArtistAlbumsResult{albums: albums, err: err}
				}
			}()
		}
		for i := range artists {
			jobs <- i
		}
		close(jobs)
		wg.Wait()
	}

	seen := map[int]bool{}
	answered := 0
	releases := make([]RadarRelease, 0)
	for i, artist := range artists {
		res := results[i]
		if res.err != nil {
			// Deezer out of reach for one artist: keep yesterday's releases.
			for _, prev := range previousByArtist[artist.ID] {
				id, _ := strconv.Atoi(prev.ID)
				if seen[id] {
					continue
				}
				seen[id] = true
				releases = append(releases, prev)
			}
			continue
		}
		answered++
		fresh := radarFresh(res.albums, start, end, radarPerArtist)
		for _, album := range fresh {
			if seen[album.ID] {
				continue
			}
			seen[album.ID] = true
			recordType := strings.ToLower(strings.TrimSpace(album.RecordType))
			if recordType == "" {
				recordType = "album"
			}
			releases = append(releases, RadarRelease{
				ID:       strconv.Itoa(album.ID),
				Title:    album.Title,
				Artist:   artist,
				Released: album.ReleaseDate,
				Type:     recordType,
				Cover:    album.CoverMedium,
				Link:     album.Link,
			})
		}
	}
	if len(artists) > 0 && answered == 0 {
		return result, errors.New("Deezer couldn't be reached")
	}
	sort.SliceStable(releases, func(i, j int) bool {
		if releases[i].Released != releases[j].Released {
			return releases[i].Released > releases[j].Released
		}
		return releases[i].ID < releases[j].ID
	})

	// Match releases against the server: an album of the same name by the
	// release's artist, one under another credit, or a single song for a single.
	artistAlbums := map[string][]subsonic.Album{}
	loadArtistAlbums := func(artistID string) []subsonic.Album {
		if artistID == "" {
			return nil
		}
		if albums, ok := artistAlbums[artistID]; ok {
			return albums
		}
		full, err := client.GetArtist(ctx, artistID)
		albums := []subsonic.Album{}
		if err == nil {
			albums = full.Albums
		}
		artistAlbums[artistID] = albums
		return albums
	}

	heard := map[string]bool{}
	shown := make([]RadarRelease, 0, len(releases))
	for _, release := range releases {
		if opts.hidden[release.ID] || radarArtistUnfollowed(release.Artist, opts.unfollowed) {
			continue
		}
		onServer, matched := radarFindReleaseSongs(ctx, client, release, loadArtistAlbums(release.Artist.ID))
		if matched {
			newSongs := radarNewSongs(onServer, release, radarEarlyDays)
			lackingCount := 0
			if tracks, trackErr := catalog.tracks(ctx, release.ID); trackErr == nil {
				if len(tracks) > 0 {
					result.tracks[release.ID] = radarTrackCache{Tracks: tracks, Fetched: opts.now}
				}
				lackingCount = len(radarTrackUnheld(tracks, onServer))
			}
			if lackingCount > 0 {
				result.lacking[release.ID] = lackingCount
			}
			if len(newSongs) > 0 {
				result.inLibrary[release.ID] = cloneSubsonicSongs(newSongs)
			}
			if len(newSongs) == 0 && lackingCount == 0 {
				heard[release.ID] = true
			}
		}
		if heard[release.ID] {
			continue
		}
		shown = append(shown, release)
	}
	result.releases = shown
	return result, nil
}

func radarFindReleaseSongs(ctx context.Context, client *subsonic.Client, release RadarRelease, artistAlbums []subsonic.Album) ([]subsonic.Song, bool) {
	var album *subsonic.Album
	for i := range artistAlbums {
		if radarSameTitle(artistAlbums[i].Name, release.Title) {
			candidate := artistAlbums[i]
			album = &candidate
			break
		}
	}
	if album == nil {
		if hits, err := client.Search3(ctx, release.Title, 0, 20, 0); err == nil {
			for i := range hits.Albums {
				candidate := hits.Albums[i]
				if radarSameTitle(candidate.Name, release.Title) && radarCredits(candidate.Artist, release.Artist.Name) {
					album = &candidate
					break
				}
			}
		}
	}
	if album != nil {
		if full, err := client.GetAlbum(ctx, album.ID); err == nil {
			return full.Songs, true
		}
	}
	if strings.EqualFold(strings.TrimSpace(release.Type), "single") {
		if hits, err := client.Search3(ctx, release.Title, 0, 0, 20); err == nil {
			for _, song := range hits.Songs {
				if radarSameTitle(song.Title, release.Title) && radarCredits(song.Artist, release.Artist.Name) {
					return []subsonic.Song{song}, true
				}
			}
		}
	}
	return nil, false
}

// LoadRadarTracks fetches the track list of one release for its detail page.
// force asks for a fresh list even when a recent one is cached.
func (a *App) LoadRadarTracks(releaseID string, force bool) {
	a.mu.Lock()
	if releaseID == "" || !a.Cfg.View().RadarEnabled {
		a.mu.Unlock()
		return
	}
	found := false
	for _, release := range a.radar.Releases {
		if release.ID == releaseID {
			found = true
			break
		}
	}
	if !found {
		a.mu.Unlock()
		return
	}
	if cache, ok := a.radarTracks[releaseID]; ok && len(cache.Tracks) > 0 && !force {
		if a.nowTime().Sub(cache.Fetched) < radarPreviewAge {
			a.mu.Unlock()
			return
		}
	}
	if a.radarTrackLoading[releaseID] {
		a.mu.Unlock()
		return
	}
	catalog := a.radarCatalog
	if catalog == nil {
		catalog = newRadarCatalogClient()
		a.radarCatalog = catalog
	}
	if a.radarTrackLoading == nil {
		a.radarTrackLoading = map[string]bool{}
	}
	a.radarTrackLoading[releaseID] = true
	if a.radarTrackErrors != nil {
		delete(a.radarTrackErrors, releaseID)
	}
	seq := a.radarSeq
	serverID := a.server.ID
	a.mu.Unlock()

	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		tracks, err := catalog.tracks(ctx, releaseID)
		a.mu.Lock()
		defer a.mu.Unlock()
		if seq != a.radarSeq || a.server.ID != serverID {
			return
		}
		delete(a.radarTrackLoading, releaseID)
		if err != nil {
			if a.radarTrackErrors == nil {
				a.radarTrackErrors = map[string]string{}
			}
			a.radarTrackErrors[releaseID] = err.Error()
			a.appendLogLocked("Radar: could not load release tracks: " + err.Error())
			return
		}
		if a.radarTracks == nil {
			a.radarTracks = map[string]radarTrackCache{}
		}
		a.radarTracks[releaseID] = radarTrackCache{Tracks: tracks, Fetched: a.nowTime()}
		if a.radarTrackErrors != nil {
			delete(a.radarTrackErrors, releaseID)
		}
	}()
}

func radarSelectedReleaseSongs(release RadarRelease, state RadarState, tracks map[string]radarTrackCache) []subsonic.Song {
	onServer := state.InLibrary[release.ID]
	if cache, ok := tracks[release.ID]; ok && len(cache.Tracks) > 0 {
		return RadarReleaseSongs(release, cache.Tracks, onServer)
	}
	if len(onServer) > 0 {
		return cloneSubsonicSongs(onServer)
	}
	return nil
}

func radarReleaseContribution(release RadarRelease, state RadarState, tracks map[string]radarTrackCache) radarPlaylistEntry {
	if songs, ok := state.InLibrary[release.ID]; ok && len(songs) > 0 {
		return radarPlaylistEntry{Release: release, Songs: cloneSubsonicSongs(songs)}
	}
	if cache, ok := tracks[release.ID]; ok && len(cache.Tracks) > 0 {
		return radarPlaylistEntry{Release: release, Tracks: cloneRadarTracks(cache.Tracks)}
	}
	return radarPlaylistEntry{Release: release}
}

func radarQueueForRelease(state RadarState, tracks map[string]radarTrackCache, releaseID string) ([]subsonic.Song, string) {
	var selected *RadarRelease
	for i := range state.Releases {
		if state.Releases[i].ID == releaseID {
			rel := state.Releases[i]
			selected = &rel
			break
		}
	}
	if selected == nil {
		return nil, ""
	}
	selectedSongs := radarSelectedReleaseSongs(*selected, state, tracks)
	var newer, older []radarPlaylistEntry
	for _, release := range state.Releases {
		if release.ID == selected.ID {
			continue
		}
		entry := radarReleaseContribution(release, state, tracks)
		if release.Released > selected.Released {
			newer = append(newer, entry)
		} else {
			older = append(older, entry)
		}
	}
	seen := map[string]bool{}
	out := make([]subsonic.Song, 0, len(selectedSongs))
	appendUnique := func(songs []subsonic.Song) {
		for _, song := range songs {
			if song.ID == "" || seen[song.ID] {
				continue
			}
			seen[song.ID] = true
			out = append(out, song)
		}
	}
	appendUnique(radarPlaylist(newer, 3))
	appendUnique(selectedSongs)
	appendUnique(radarPlaylist(older, 3))
	startID := ""
	if len(selectedSongs) > 0 {
		startID = selectedSongs[0].ID
	}
	return out, startID
}

func radarQueueAll(state RadarState, tracks map[string]radarTrackCache) []subsonic.Song {
	entries := make([]radarPlaylistEntry, 0, len(state.Releases))
	for _, release := range state.Releases {
		entries = append(entries, radarReleaseContribution(release, state, tracks))
	}
	return radarPlaylist(entries, 3)
}

// PlayRadar plays the whole radar queue, fetching previews for releases the
// server does not have yet. With shuffle the queue order is shuffled.
func (a *App) PlayRadar(shuffle bool) {
	a.mu.Lock()
	if !a.Cfg.View().RadarEnabled || len(a.radar.Releases) == 0 {
		a.mu.Unlock()
		return
	}
	catalog := a.radarCatalog
	state := a.radarStateSnapshotLocked()
	cacheCopy := make(map[string]radarTrackCache, len(a.radarTracks))
	for id, cache := range a.radarTracks {
		cacheCopy[id] = radarTrackCache{Tracks: cloneRadarTracks(cache.Tracks), Fetched: cache.Fetched}
	}
	seq := a.radarSeq
	serverID := a.server.ID
	a.mu.Unlock()

	go func() {
		fetched := map[string]radarTrackCache{}
		ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
		defer cancel()
		for _, release := range state.Releases {
			if len(state.InLibrary[release.ID]) > 0 {
				continue
			}
			if cache, ok := cacheCopy[release.ID]; ok && len(cache.Tracks) > 0 && a.nowTime().Sub(cache.Fetched) < radarPreviewAge {
				continue
			}
			if catalog == nil {
				continue
			}
			tracks, err := catalog.tracks(ctx, release.ID)
			if err != nil {
				continue
			}
			fetched[release.ID] = radarTrackCache{Tracks: tracks, Fetched: a.nowTime()}
		}
		a.mu.Lock()
		defer a.mu.Unlock()
		if seq != a.radarSeq || a.server.ID != serverID {
			return
		}
		if a.radarTracks == nil {
			a.radarTracks = map[string]radarTrackCache{}
		}
		for id, cache := range fetched {
			a.radarTracks[id] = cache
		}
		queue := radarQueueAll(a.radar, a.radarTracks)
		if len(queue) == 0 {
			a.setNoteLocked("Radar has nothing to play.")
			return
		}
		a.playListLocked(queue, 0, shuffle)
	}()
}

// PlayRadarRelease plays a release's tracks in its own order and continues
// through the rest of the radar. songID selects the starting track; empty starts
// at the top of the release.
func (a *App) PlayRadarRelease(releaseID, songID string, shuffle bool) {
	a.mu.Lock()
	if releaseID == "" || !a.Cfg.View().RadarEnabled {
		a.mu.Unlock()
		return
	}
	found := false
	for _, release := range a.radar.Releases {
		if release.ID == releaseID {
			found = true
			break
		}
	}
	if !found {
		a.mu.Unlock()
		return
	}
	catalog := a.radarCatalog
	seq := a.radarSeq
	serverID := a.server.ID
	cache, hasCache := a.radarTracks[releaseID]
	needTracks := !hasCache || len(cache.Tracks) == 0 || a.nowTime().Sub(cache.Fetched) >= radarPreviewAge
	a.mu.Unlock()

	go func() {
		if needTracks && catalog != nil {
			ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
			tracks, err := catalog.tracks(ctx, releaseID)
			cancel()
			a.mu.Lock()
			if seq != a.radarSeq || a.server.ID != serverID {
				a.mu.Unlock()
				return
			}
			if err != nil {
				if a.radarTrackErrors == nil {
					a.radarTrackErrors = map[string]string{}
				}
				a.radarTrackErrors[releaseID] = err.Error()
			} else {
				if a.radarTracks == nil {
					a.radarTracks = map[string]radarTrackCache{}
				}
				a.radarTracks[releaseID] = radarTrackCache{Tracks: tracks, Fetched: a.nowTime()}
				if a.radarTrackErrors != nil {
					delete(a.radarTrackErrors, releaseID)
				}
			}
			a.mu.Unlock()
		}
		a.mu.Lock()
		defer a.mu.Unlock()
		if seq != a.radarSeq || a.server.ID != serverID {
			return
		}
		queue, startID := radarQueueForRelease(a.radar, a.radarTracks, releaseID)
		start := 0
		target := songID
		if target == "" {
			target = startID
		}
		if target != "" {
			for i, song := range queue {
				if song.ID == target {
					start = i
					break
				}
			}
		}
		if len(queue) == 0 {
			a.setNoteLocked("No previews for this release.")
			return
		}
		a.playListLocked(queue, start, shuffle)
	}()
}

func (a *App) removeRadarReleasesLocked(keep func(RadarRelease) bool) {
	removed := map[string]bool{}
	kept := make([]RadarRelease, 0, len(a.radar.Releases))
	for _, release := range a.radar.Releases {
		if keep(release) {
			kept = append(kept, release)
		} else {
			removed[release.ID] = true
		}
	}
	if len(removed) == 0 {
		return
	}
	a.radar.Releases = kept
	for id := range removed {
		delete(a.radar.InLibrary, id)
		delete(a.radar.Lacking, id)
		delete(a.radarTracks, id)
		delete(a.radarTrackErrors, id)
		delete(a.radarTrackLoading, id)
	}
}

// HideRadarRelease removes one release from the radar for good.
func (a *App) HideRadarRelease(releaseID string) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if releaseID == "" {
		return
	}
	if a.radarHidden == nil {
		a.radarHidden = map[string]bool{}
	}
	a.radarHidden[releaseID] = true
	a.removeRadarReleasesLocked(func(release RadarRelease) bool { return release.ID != releaseID })
	a.persistRadarLocked()
	a.setNoteLocked("Release hidden.")
}

// UnfollowRadarArtist stops following an artist and removes all their releases.
func (a *App) UnfollowRadarArtist(artist subsonic.ArtistRef) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if strings.TrimSpace(artist.ID) == "" && strings.TrimSpace(artist.Name) == "" {
		return
	}
	exists := false
	key := radarNameKey(artist.Name)
	for _, existing := range a.radarUnfollowed {
		if (artist.ID != "" && existing.ID == artist.ID) ||
			(key != "" && radarNameKey(existing.Name) == key) {
			exists = true
			break
		}
	}
	if !exists {
		next := make([]subsonic.ArtistRef, len(a.radarUnfollowed)+1)
		copy(next, a.radarUnfollowed)
		next[len(a.radarUnfollowed)] = artist
		a.radarUnfollowed = next
	}
	idSet := map[string]bool{}
	nameSet := map[string]bool{}
	if artist.ID != "" {
		idSet[artist.ID] = true
	}
	if key != "" {
		nameSet[key] = true
	}
	a.removeRadarReleasesLocked(func(release RadarRelease) bool {
		if idSet[release.Artist.ID] {
			return false
		}
		if k := radarNameKey(release.Artist.Name); k != "" && nameSet[k] {
			return false
		}
		return true
	})
	a.persistRadarLocked()
	name := strings.TrimSpace(artist.Name)
	if name == "" {
		name = "artist"
	}
	a.setNoteLocked("Stopped following " + name + ".")
}

// FollowRadarArtist brings an unfollowed artist back for the next refresh.
func (a *App) FollowRadarArtist(artist subsonic.ArtistRef) {
	a.mu.Lock()
	defer a.mu.Unlock()
	key := radarNameKey(artist.Name)
	kept := make([]subsonic.ArtistRef, 0, len(a.radarUnfollowed))
	for _, existing := range a.radarUnfollowed {
		if (artist.ID != "" && existing.ID == artist.ID) ||
			(key != "" && radarNameKey(existing.Name) == key) {
			continue
		}
		kept = append(kept, existing)
	}
	a.radarUnfollowed = kept
	a.persistRadarLocked()
	name := strings.TrimSpace(artist.Name)
	if name == "" {
		name = "artist"
	}
	a.setNoteLocked("Following " + name + " again.")
}
