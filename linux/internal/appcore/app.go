package appcore

import (
	"context"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/audio"
	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/desktop"
	"github.com/noanGit/aura-crossplatform/linux/internal/discordrpc"
	"github.com/noanGit/aura-crossplatform/linux/internal/discover"
	"github.com/noanGit/aura-crossplatform/linux/internal/downloads"
	"github.com/noanGit/aura-crossplatform/linux/internal/history"
	"github.com/noanGit/aura-crossplatform/linux/internal/playback"
	"github.com/noanGit/aura-crossplatform/linux/internal/secrets"
	"github.com/noanGit/aura-crossplatform/linux/internal/songlink"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

const (
	SongsPageSize     = 50
	AlbumsPageSize    = 30
	ArtistsPageSize   = 30
	FavoritesPageSize = 100
	AppVersion        = "0.13.1"
)

type LogEntry struct {
	Time    time.Time
	Message string
}

type LibraryScanState struct {
	Scanning bool
	Full     bool
	Count    int64
	Error    string
}

type RouteState struct {
	Name       string
	Title      string
	Subtitle   string
	Message    string
	DetailKind string
}

type DetailState struct {
	Kind     string
	ID       string
	Loading  bool
	Error    string
	Album    *subsonic.AlbumWithSongs
	Artist   *subsonic.ArtistWithAlbums
	Playlist *subsonic.PlaylistWithSongs
}

type HomeState struct {
	Loading  bool
	Loaded   bool
	Error    string
	Newest   []subsonic.Album
	Recent   []subsonic.Album
	Frequent []subsonic.Album
	Random   []subsonic.Album
}

type SearchState struct {
	Query   string
	Loading bool
	Loaded  bool
	Error   string
	Result  subsonic.SearchResult3
}

type LyricsState struct {
	Doc      LyricsDocument
	Message  string
	Loading  bool
	HasDoc   bool
	Active   int
	TrackKey string
}

// TrackInfoState holds the song currently shown by the Get Info modal and
// whether the full getSong details are still being fetched from the server.
type TrackInfoState struct {
	SongID  string
	Song    subsonic.Song
	Loading bool
	Error   string
}

// ShareState holds the streaming-platform links resolved for the open Share
// sheet. Kind is "song", "album" or "artist"; TargetID identifies the item
// and SongID is kept for song shares.
type ShareState struct {
	Kind     string
	TargetID string
	SongID   string
	Loading  bool
	Links    songlink.SongLinks
}

type Snapshot struct {
	Paths config.Paths
	Cfg   config.Config

	Connected   bool
	Connecting  bool
	ConnectNote string
	Note        string
	Server      subsonic.Server

	Route        RouteState
	Detail       DetailState
	CanBack      bool
	CanForward   bool
	HistoryIndex int

	LibraryAlbums             []subsonic.Album
	LibraryArtists            []subsonic.Artist
	LibrarySongs              []subsonic.Song
	LibraryStarred            subsonic.Starred2
	AlbumsLoaded              bool
	SongsLoaded               bool
	ArtistsLoaded             bool
	FavoritesLoaded           bool
	PrefetchStarted           bool
	Playlists                 []subsonic.Playlist
	PlaylistsLoaded           bool
	PlaylistsLoading          bool
	PlaylistsError            string
	Home                      HomeState
	Search                    SearchState
	FavOverrides              map[string]bool
	AlbumFavOverrides         map[string]bool
	ArtistFavOverrides        map[string]bool
	Ratings                   map[string]int
	Share                     ShareState
	ClipboardText             string
	ClipboardSeq              uint64
	Queue                     []subsonic.Song
	QueuePos                  int
	Shuffle                   bool
	Repeat                    playback.RepeatMode
	CurrentSong               *subsonic.Song
	Playing                   bool
	TrackLoaded               bool
	PositionMS                int64
	DurationMS                int64
	Fraction                  float64
	UserVolume                float64
	OutputVolume              float64
	PitchSemitones            int
	CrossfadeActive           bool
	Lyrics                    LyricsState
	TrackInfo                 TrackInfoState
	LyricsActive              bool
	LyricsDocument            LyricsDocument
	LyricsActiveIndex         int
	Downloads                 []downloads.Job
	DownloadStats             downloads.Stats
	DownloadedSongIDs         map[string]bool
	Wrapped                   WrappedState
	Radar                     RadarState
	Mixes                     []discover.Mix
	MixesReady                bool
	Accent                    string
	AccentR, AccentG, AccentB float64

	LastfmConfigured       bool
	LastfmConnecting       bool
	LastfmError            string
	LastfmScrobbles        int
	GeminiConfigured       bool
	GeminiChecking         bool
	GeminiCheckOK          bool
	GeminiCheckError       string
	Logs                   []LogEntry
	MusicFolders           []subsonic.MusicFolder
	MusicFoldersLoaded     bool
	Genres                 []subsonic.GenreEntry
	GenresLoaded           bool
	Scan                   LibraryScanState
	CacheBytes             int64
	LyricsServerTesting    bool
	LyricsServerCheckOK    bool
	LyricsServerCheckError string
}

type historyEntry struct {
	key     string
	restore func()
}

type detailRequest struct {
	kind     string
	album    subsonic.Album
	artist   subsonic.Artist
	playlist subsonic.Playlist
}

// App is the framework-neutral state machine for the Linux client.
// All exported methods are safe to call from any goroutine.
type App struct {
	*Controller

	mu sync.Mutex

	client *subsonic.Client
	server subsonic.Server

	connected   bool
	connecting  bool
	connectNote string
	note        string

	route  RouteState
	detail DetailState

	history         []historyEntry
	historyIndex    int
	suppressHistory bool
	detailOrigin    string
	detailSeq       uint64
	lastDetailReq   detailRequest

	// Library prefetch state.
	libraryAlbums   []subsonic.Album
	libraryArtists  []subsonic.Artist
	librarySongs    []subsonic.Song
	libraryStarred  subsonic.Starred2
	albumsLoaded    bool
	songsLoaded     bool
	artistsLoaded   bool
	favoritesLoaded bool
	prefetchStarted bool
	prefetchCancel  context.CancelFunc
	prefetchSeq     atomic.Uint64

	home    HomeState
	homeSeq uint64

	playlists        []subsonic.Playlist
	playlistsLoaded  bool
	playlistsLoading bool
	playlistsError   string

	search SearchState

	// Playback state.
	player            *audio.Player
	crossPlayer       *audio.Player
	queue             *playback.Queue
	mpris             *desktop.Service
	currentSong       *subsonic.Song
	queueView         []subsonic.Song
	userVolume        float64
	outputVolume      float64
	pitchSemitones    int
	fadeSeq           uint64
	trackLoaded       bool
	crossfadeActive   bool
	crossfadePrevSong *subsonic.Song
	crossfadeStart    time.Time
	crossfadeDur      time.Duration
	isPlaying         bool
	streamBaseMS      int64
	seekTargetMS      int64
	seekStarted       time.Time
	seekGraceUntil    time.Time
	positionMS        int64
	durationMS        int64
	fraction          float64
	lastPersistVolume float64
	mprisArtKey       string

	now    func() time.Time
	listen *listenSession

	favOverrides       map[string]bool
	albumFavOverrides  map[string]bool
	artistFavOverrides map[string]bool
	ratingOverrides    map[string]int
	songLinks          *songlink.Service
	share              ShareState
	shareSeq           uint64
	clipboardText      string
	clipboardSeq       uint64

	coverInFlight map[string]bool
	coverReady    func()

	lyrics          LyricsState
	lyricsActive    bool
	lyricsSeq       uint64
	lyricsDoc       LyricsDocument
	lyricsActiveIdx int

	trackInfo    TrackInfoState
	trackInfoSeq uint64

	downloads *downloads.Manager

	playHistory     *history.Store
	historyDirty    atomic.Bool
	wrapped         WrappedState
	wrappedKind     string
	wrappedRef      time.Time
	wrappedCacheKey string

	mixes      []discover.Mix
	mixesReady bool
	mixesNonce int64

	radar             RadarState
	radarSeq          uint64
	radarHidden       map[string]bool
	radarUnfollowed   []subsonic.ArtistRef
	radarTracks       map[string]radarTrackCache
	radarTrackLoading map[string]bool
	radarTrackErrors  map[string]string
	radarCatalog      *radarCatalogClient

	discord           *discordrpc.Client
	discordActive     bool
	discordSongKey    string
	discordPlaying    bool
	discordDurationMS int64
	discordLastPosMS  int64
	discordLastSent   time.Time
	discordArtKey     string
	discordArtURL     string

	genres        []subsonic.GenreEntry
	genresLoaded  bool
	genresLoading bool
	genresSeq     uint64

	musicFolders        []subsonic.MusicFolder
	musicFoldersLoaded  bool
	musicFoldersLoading bool
	musicFoldersSeq     uint64

	scan LibraryScanState

	scrobbleSubmitted   bool
	nowPlayingSubmitted bool

	lastfmConnecting bool
	lastfmError      string
	lastfmScrobbles  int
	lastfmSeq        uint64

	geminiChecking   bool
	geminiCheckOK    bool
	geminiCheckError string
	geminiSeq        uint64

	lyricsServerTesting    bool
	lyricsServerCheckOK    bool
	lyricsServerCheckError string
	lyricsServerSeq        uint64

	cacheBytes   int64
	cacheBytesAt time.Time

	downloadGen       uint64
	downloadValid     bool
	downloadJobs      []downloads.Job
	downloadStats     downloads.Stats
	downloadedSongIDs map[string]bool

	logs []LogEntry

	stopCh chan struct{}
}

func New(paths config.Paths) (*App, error) {
	ctrl, err := newController(paths)
	if err != nil {
		return nil, err
	}
	a := &App{
		Controller:         ctrl,
		player:             audio.New(),
		queue:              playback.NewQueue(),
		favOverrides:       map[string]bool{},
		albumFavOverrides:  map[string]bool{},
		artistFavOverrides: map[string]bool{},
		ratingOverrides:    map[string]int{},
		songLinks:          songlink.NewService(),
		coverInFlight:      map[string]bool{},
		radarHidden:        map[string]bool{},
		radarTracks:        map[string]radarTrackCache{},
		radarTrackLoading:  map[string]bool{},
		radarTrackErrors:   map[string]string{},
		radarCatalog:       newRadarCatalogClient(),
		stopCh:             make(chan struct{}),
		route:              RouteState{Name: "home"},
		now:                time.Now,
	}
	cfg := a.Cfg.View()
	a.userVolume = clamp01(cfg.Volume)
	if a.userVolume == 0 && cfg.Volume == 0 {
		a.userVolume = 0
	}
	a.lastPersistVolume = a.userVolume
	a.setPlayerVolumeLocked(a.player, a.userVolume, nil)
	a.applyEQLocked()
	if dm, err := downloads.NewManager(paths.DownloadsDir, downloads.Options{UserAgent: "Aura Crossplatform/1.0"}); err == nil {
		a.downloads = dm
	} else {
		a.note = "Download queue error: " + err.Error()
		a.appendLogLocked(a.note)
	}
	if store, err := history.OpenStore(paths.DataDir); err == nil {
		a.playHistory = store
	}
	a.wrappedKind = history.PeriodYear
	a.wrappedRef = a.nowTime()
	if _, err := a.Restore(); err == nil {
		a.client = a.Client()
		a.server = a.Server()
	}
	a.mu.Lock()
	a.loadRadarStoreLocked()
	a.mu.Unlock()
	a.startMPRIS()
	a.startDiscord()
	go a.tickLoop()
	return a, nil
}

func (a *App) Close() {
	select {
	case <-a.stopCh:
	default:
		close(a.stopCh)
	}
	a.mu.Lock()
	if a.prefetchCancel != nil {
		a.prefetchCancel()
	}
	a.finalizeListenSessionLocked(false, a.nowTime())
	dm := a.downloads
	discord := a.discord
	if a.player != nil {
		a.player.Close()
	}
	if a.crossPlayer != nil {
		a.crossPlayer.Close()
	}
	if a.mpris != nil {
		_ = a.mpris.Close()
	}
	a.mu.Unlock()
	if discord != nil {
		discord.Close()
	}
	if dm != nil {
		_ = dm.Close()
	}
}

func clamp01(v float64) float64 {
	if v < 0 {
		return 0
	}
	if v > 1 {
		return 1
	}
	return v
}

func clampRange(v float64, lo, hi int) int {
	if v < float64(lo) {
		return lo
	}
	if v > float64(hi) {
		return hi
	}
	return int(v)
}

func AccentRGB(hex string) (float64, float64, float64) {
	hex = strings.TrimPrefix(strings.TrimSpace(hex), "#")
	if len(hex) != 6 {
		return 1, 0.18, 0.33
	}
	parse := func(s string) float64 {
		var v int
		for _, c := range s {
			v <<= 4
			switch {
			case c >= '0' && c <= '9':
				v |= int(c - '0')
			case c >= 'a' && c <= 'f':
				v |= int(c-'a') + 10
			case c >= 'A' && c <= 'F':
				v |= int(c-'A') + 10
			default:
				return 128
			}
		}
		return float64(v) / 255
	}
	return parse(hex[0:2]), parse(hex[2:4]), parse(hex[4:6])
}

func (a *App) Snapshot() Snapshot {
	a.mu.Lock()
	defer a.mu.Unlock()
	cfg := a.Cfg.View()
	// Override maps and log/folder/genre slices are copy-on-write or replaced
	// wholesale when mutated, so the snapshot can share them without cloning
	// on every frame.
	fav := a.favOverrides
	if fav == nil {
		fav = map[string]bool{}
	}
	albumFav := a.albumFavOverrides
	if albumFav == nil {
		albumFav = map[string]bool{}
	}
	artistFav := a.artistFavOverrides
	if artistFav == nil {
		artistFav = map[string]bool{}
	}
	ratings := a.ratingOverrides
	if ratings == nil {
		ratings = map[string]int{}
	}
	lyricsDoc := a.lyricsDoc
	accent := cfg.Accent
	if accent == "" {
		accent = "#FF2E54"
	}
	ar, ag, ab := AccentRGB(accent)
	detail := a.detail
	lyricsState := a.lyrics
	lyricsState.Doc = a.lyricsDoc
	lyricsState.Active = a.lyricsActiveIdx
	downloadJobs, downloadStats, downloadedSongIDs := a.downloadSnapshotLocked()
	wrappedState := a.wrappedSnapshotLocked()
	if a.route.Name == "made" && a.songsLoaded && !a.mixesReady {
		a.generateMixesLocked()
	}
	globalSecret := a.Secrets.Get(secrets.GlobalKey)
	logs := a.logs
	musicFolders := a.musicFolders
	genres := a.genres
	snap := Snapshot{
		Paths:                  a.Paths,
		Cfg:                    cfg,
		Connected:              a.connected,
		Connecting:             a.connecting,
		ConnectNote:            a.connectNote,
		Note:                   a.note,
		Server:                 a.server,
		Route:                  a.route,
		Detail:                 detail,
		CanBack:                a.historyIndex > 0,
		CanForward:             a.historyIndex >= 0 && a.historyIndex < len(a.history)-1,
		HistoryIndex:           a.historyIndex,
		LibraryAlbums:          a.libraryAlbums,
		LibraryArtists:         a.libraryArtists,
		LibrarySongs:           a.librarySongs,
		LibraryStarred:         a.libraryStarred,
		AlbumsLoaded:           a.albumsLoaded,
		SongsLoaded:            a.songsLoaded,
		ArtistsLoaded:          a.artistsLoaded,
		FavoritesLoaded:        a.favoritesLoaded,
		PrefetchStarted:        a.prefetchStarted,
		Playlists:              a.playlists,
		PlaylistsLoaded:        a.playlistsLoaded,
		PlaylistsLoading:       a.playlistsLoading,
		PlaylistsError:         a.playlistsError,
		Home:                   a.home,
		Search:                 a.search,
		FavOverrides:           fav,
		AlbumFavOverrides:      albumFav,
		ArtistFavOverrides:     artistFav,
		Ratings:                ratings,
		Share:                  a.share,
		ClipboardText:          a.clipboardText,
		ClipboardSeq:           a.clipboardSeq,
		Queue:                  a.queueView,
		QueuePos:               a.queue.Position(),
		Shuffle:                a.queue.Shuffle(),
		Repeat:                 a.queue.Repeat(),
		CurrentSong:            a.currentSong,
		Playing:                a.isPlaying,
		TrackLoaded:            a.trackLoaded,
		PositionMS:             a.positionMS,
		DurationMS:             a.durationMS,
		Fraction:               a.fraction,
		UserVolume:             a.userVolume,
		OutputVolume:           a.outputVolume,
		PitchSemitones:         a.pitchSemitones,
		CrossfadeActive:        a.crossfadeActive,
		Lyrics:                 lyricsState,
		TrackInfo:              a.trackInfo,
		LyricsActive:           a.lyricsActive,
		LyricsDocument:         lyricsDoc,
		LyricsActiveIndex:      a.lyricsActiveIdx,
		Downloads:              downloadJobs,
		DownloadStats:          downloadStats,
		DownloadedSongIDs:      downloadedSongIDs,
		Wrapped:                wrappedState,
		Radar:                  a.radarStateSnapshotLocked(),
		Mixes:                  a.mixes,
		MixesReady:             a.mixesReady,
		Accent:                 accent,
		AccentR:                ar,
		AccentG:                ag,
		AccentB:                ab,
		LastfmConfigured:       cfg.LastfmUsername != "" && globalSecret.LastfmAPIKey != "",
		LastfmConnecting:       a.lastfmConnecting,
		LastfmError:            a.lastfmError,
		LastfmScrobbles:        a.lastfmScrobbles,
		GeminiConfigured:       globalSecret.GeminiAPIKey != "",
		GeminiChecking:         a.geminiChecking,
		GeminiCheckOK:          a.geminiCheckOK,
		GeminiCheckError:       a.geminiCheckError,
		Logs:                   logs,
		MusicFolders:           musicFolders,
		MusicFoldersLoaded:     a.musicFoldersLoaded,
		Genres:                 genres,
		GenresLoaded:           a.genresLoaded,
		Scan:                   a.scan,
		CacheBytes:             a.cacheBytesLocked(),
		LyricsServerTesting:    a.lyricsServerTesting,
		LyricsServerCheckOK:    a.lyricsServerCheckOK,
		LyricsServerCheckError: a.lyricsServerCheckError,
	}
	return snap
}

func (a *App) downloadSnapshotLocked() ([]downloads.Job, downloads.Stats, map[string]bool) {
	if a.downloads == nil {
		return nil, downloads.Stats{}, map[string]bool{}
	}
	gen := a.downloads.Generation()
	if a.downloadValid && a.downloadGen == gen {
		return a.downloadJobs, a.downloadStats, a.downloadedSongIDs
	}
	jobs := a.downloads.Jobs()
	stats := a.downloads.Stats()
	ids := make(map[string]bool)
	for _, job := range jobs {
		if job.Status == downloads.StatusCompleted {
			id := job.SongID
			if id == "" {
				id = job.ID
			}
			if id != "" {
				ids[id] = true
			}
		}
	}
	a.downloadGen = gen
	a.downloadValid = true
	a.downloadJobs = jobs
	a.downloadStats = stats
	a.downloadedSongIDs = ids
	return jobs, stats, ids
}

func (a *App) refreshQueueLocked() {
	a.queueView = a.queue.Ordered()
}

func (a *App) appendLogLocked(message string) {
	message = strings.TrimSpace(message)
	if message == "" {
		return
	}
	// Copy on write: snapshots may still reference the previous slice.
	keep := len(a.logs)
	if keep >= 200 {
		keep = 199
	}
	next := make([]LogEntry, 0, keep+1)
	if keep > 0 {
		next = append(next, a.logs[len(a.logs)-keep:]...)
	}
	next = append(next, LogEntry{Time: time.Now(), Message: message})
	a.logs = next
}

func (a *App) appendLog(message string) {
	a.mu.Lock()
	a.appendLogLocked(message)
	a.mu.Unlock()
}

func (a *App) setNoteLocked(text string) {
	if text == a.note {
		return
	}
	a.note = text
	a.appendLogLocked(text)
}

func (a *App) SetNote(text string) {
	a.mu.Lock()
	a.setNoteLocked(text)
	a.mu.Unlock()
}

func (a *App) ClientForUI() *subsonic.Client {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.client
}

func ServerDisplayName(srv subsonic.Server) string {
	name := strings.TrimSpace(srv.FriendlyName)
	if name != "" && name != "Server" {
		return name
	}
	host := strings.TrimPrefix(strings.TrimPrefix(srv.URL, "https://"), "http://")
	if i := strings.Index(host, "/"); i >= 0 {
		host = host[:i]
	}
	if host != "" {
		return host
	}
	return srv.Username
}

func (a *App) serverLabelLocked() string {
	if a.server.URL == "" {
		return ""
	}
	return a.server.URL + " / " + a.server.Username
}

func (a *App) ServerSecret(id string) secrets.Secret {
	return a.Secrets.Get(id)
}

func (a *App) StartConnect(rawURL, username, password string) {
	rawURL = strings.TrimSpace(rawURL)
	username = strings.TrimSpace(username)
	a.mu.Lock()
	if a.connecting {
		a.mu.Unlock()
		return
	}
	if rawURL == "" || username == "" {
		a.connectNote = "Server URL and username are required."
		a.appendLogLocked("Connection failed: " + a.connectNote)
		a.mu.Unlock()
		return
	}
	a.connecting = true
	a.connectNote = "Connecting to server..."
	a.appendLogLocked("Connecting to " + rawURL)
	ctrl := a.Controller
	a.mu.Unlock()
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		srv, err := ctrl.Connect(ctx, rawURL, username, password, nil)
		a.mu.Lock()
		a.connecting = false
		if err != nil {
			a.connectNote = err.Error()
			a.appendLogLocked("Connection failed: " + err.Error())
			a.mu.Unlock()
			return
		}
		a.connectNote = ""
		a.onConnectedLocked(srv)
		a.mu.Unlock()
	}()
}

func (a *App) AutoConnect() {
	a.mu.Lock()
	if a.connecting {
		a.mu.Unlock()
		return
	}
	if a.Controller.Client() == nil {
		a.mu.Unlock()
		return
	}
	a.connecting = true
	a.connectNote = "Connecting to saved server..."
	a.appendLogLocked("Connecting to saved server...")
	client := a.Controller.Client()
	server := a.Controller.Server()
	a.mu.Unlock()
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		ok, err := client.Ping(ctx)
		a.mu.Lock()
		a.connecting = false
		if err != nil || !ok {
			if err != nil {
				a.connectNote = err.Error()
				a.appendLogLocked("Connection failed: " + err.Error())
			} else {
				a.connectNote = "Saved server is unreachable."
				a.appendLogLocked("Connection failed: saved server is unreachable")
			}
			a.mu.Unlock()
			return
		}
		a.connectNote = ""
		a.onConnectedLocked(server)
		a.mu.Unlock()
	}()
}

func (a *App) onConnectedLocked(srv subsonic.Server) {
	a.connected = true
	a.server = srv
	a.client = a.Controller.Client()
	a.musicFoldersSeq++
	a.musicFolders = nil
	a.musicFoldersLoaded = false
	a.musicFoldersLoading = false
	a.genresSeq++
	a.genres = nil
	a.genresLoaded = false
	a.genresLoading = false
	a.scan = LibraryScanState{}
	a.trackInfoSeq++
	a.trackInfo = TrackInfoState{}
	a.loadRadarStoreLocked()
	if a.note == "" || a.note == "Not connected" {
		a.setNoteLocked(ServerDisplayName(srv))
	}
	a.appendLogLocked("Connected to " + ServerDisplayName(srv))
	a.route = RouteState{Name: "home"}
	a.history = nil
	a.historyIndex = -1
	a.recordHistoryLocked("home")
	a.startPrefetchLocked()
	a.loadHomeLocked()
	a.restorePlaybackStateLocked()
}

// --- History ---

func (a *App) recordHistory(route string) {
	a.mu.Lock()
	a.recordHistoryLocked(route)
	a.mu.Unlock()
}

func (a *App) recordHistoryLocked(route string) {
	name := route
	r := route
	a.recordHistoryEntryLocked("route:"+name, func() {
		a.applyRouteFromHistoryLocked(r)
	})
}

func (a *App) recordHistoryEntryLocked(key string, restore func()) {
	if a.suppressHistory || key == "" {
		return
	}
	if a.historyIndex >= 0 && a.historyIndex < len(a.history) &&
		a.history[a.historyIndex].key == key && a.historyIndex == len(a.history)-1 {
		return
	}
	if a.historyIndex+1 < len(a.history) {
		trimmed := make([]historyEntry, a.historyIndex+1)
		copy(trimmed, a.history[:a.historyIndex+1])
		a.history = trimmed
	}
	a.history = append(a.history, historyEntry{key: key, restore: restore})
	a.historyIndex = len(a.history) - 1
}

func (a *App) applyRouteFromHistoryLocked(route string) {
	switch route {
	case "search":
		a.startSearchLocked(a.search.Query)
	case "settings":
		a.openSettingsLocked()
	default:
		a.selectRouteLocked(route)
	}
}

func (a *App) GoHistory(delta int) {
	a.mu.Lock()
	defer a.mu.Unlock()
	target := a.historyIndex + delta
	if target < 0 || target >= len(a.history) {
		return
	}
	a.historyIndex = target
	entry := a.history[target]
	a.suppressHistory = true
	defer func() { a.suppressHistory = false }()
	if entry.restore != nil {
		entry.restore()
	}
}

func (a *App) SelectRoute(route string) {
	a.mu.Lock()
	a.selectRouteLocked(route)
	a.mu.Unlock()
}

func (a *App) selectRouteLocked(route string) {
	a.recordHistoryLocked(route)
	switch route {
	case "home":
		a.route = RouteState{Name: "home", Title: "Home"}
		a.loadHomeLocked()
	case "made":
		a.route = RouteState{Name: "made", Title: "Made For You"}
		if a.songsLoaded {
			a.generateMixesLocked()
		}
	case "radar":
		a.route = RouteState{Name: "radar", Title: "Radar", Subtitle: "New releases from your artists"}
		a.loadRadarLocked(false)
	case "wrapped":
		a.route = RouteState{Name: "wrapped", Title: "Wrapped"}
		a.wrappedRef = a.nowTime()
		a.refreshWrappedLocked(true)
	case "songs":
		a.route = RouteState{Name: "songs", Title: "Songs"}
	case "playlists":
		a.route = RouteState{Name: "playlists", Title: "Playlists"}
		a.loadPlaylistsLocked()
	case "albums":
		a.route = RouteState{Name: "albums", Title: "Albums"}
	case "artists":
		a.route = RouteState{Name: "artists", Title: "Artists"}
	case "favorites":
		a.route = RouteState{Name: "favorites", Title: "Favorites"}
	case "downloads":
		a.route = RouteState{Name: "downloads", Title: "Downloads"}
	case "settings":
		a.openSettingsLocked()
	case "search":
		a.startSearchLocked(a.search.Query)
	}
}

func (a *App) openSettingsLocked() {
	a.route = RouteState{Name: "settings", Title: "Settings"}
	a.recordHistoryLocked("settings")
	a.ensureMusicFoldersLocked()
}

func (a *App) OpenSettings() {
	a.mu.Lock()
	a.openSettingsLocked()
	a.mu.Unlock()
}

// --- Config/settings mutations ---

func (a *App) SetFadeMS(ms int) {
	ms = clampRange(float64(ms), 0, 1000)
	_ = a.Cfg.Update(func(c *config.Config) { c.FadeMS = ms })
}

func (a *App) SetCrossfade(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) {
		c.Crossfade = on
		if on && c.CrossfadeSec <= 0 {
			c.CrossfadeSec = 3
		}
		if c.CrossfadeSec < 0 {
			c.CrossfadeSec = 0
		}
		if c.CrossfadeSec > 12 {
			c.CrossfadeSec = 12
		}
	})
}

func (a *App) SetCrossfadeSec(sec int) {
	if sec < 0 {
		sec = 0
	}
	if sec > 12 {
		sec = 12
	}
	_ = a.Cfg.Update(func(c *config.Config) {
		c.CrossfadeSec = sec
		c.Crossfade = sec > 0
	})
}

// SetCrossfadeOption applies one of the official Aura crossfade durations
// (0, 3, 6, 9 or 12 seconds); 0 disables crossfade.
func (a *App) SetCrossfadeOption(sec int) {
	if sec < 0 {
		sec = 0
	}
	if sec > 12 {
		sec = 12
	}
	_ = a.Cfg.Update(func(c *config.Config) {
		c.CrossfadeSec = sec
		c.Crossfade = sec > 0
	})
}

func (a *App) ApplyAccent(hex string) {
	_ = a.Cfg.Update(func(c *config.Config) { c.Accent = hex })
}

func (a *App) UseServer(id string) {
	a.mu.Lock()
	same := a.server.ID == id && a.connected
	a.mu.Unlock()
	if same {
		return
	}
	srv, err := a.Controller.ActivateServer(id)
	a.mu.Lock()
	defer a.mu.Unlock()
	if err != nil {
		a.setNoteLocked(err.Error())
		return
	}
	a.onServerSwitchedLocked(srv)
	a.setNoteLocked("Server switched.")
}

func (a *App) SaveServerAsync(id, friendly, rawURL, username, password string) {
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		srv, err := a.Controller.SaveServer(ctx, id, friendly, rawURL, username, password)
		a.mu.Lock()
		defer a.mu.Unlock()
		if err != nil {
			a.setNoteLocked(err.Error())
			return
		}
		a.onServerSwitchedLocked(srv)
		a.setNoteLocked("Server saved.")
	}()
}

func (a *App) onServerSwitchedLocked(srv subsonic.Server) {
	wasSettings := a.route.Name == "settings"
	a.connected = true
	a.server = srv
	a.client = a.Controller.Client()
	a.musicFoldersSeq++
	a.musicFolders = nil
	a.musicFoldersLoaded = false
	a.musicFoldersLoading = false
	a.genresSeq++
	a.genres = nil
	a.genresLoaded = false
	a.genresLoading = false
	a.scan = LibraryScanState{}
	a.trackInfoSeq++
	a.trackInfo = TrackInfoState{}
	a.loadRadarStoreLocked()
	a.setNoteLocked(ServerDisplayName(srv))
	a.appendLogLocked("Switched server to " + ServerDisplayName(srv))
	a.finalizeListenSessionLocked(false, a.nowTime())
	if a.player != nil {
		a.player.Stop()
		a.player.SetVolume(0)
	}
	if a.crossPlayer != nil {
		a.crossPlayer.Stop()
	}
	a.resetPitchLocked()
	a.crossfadeActive = false
	a.fadeSeq++
	a.currentSong = nil
	a.trackLoaded = false
	a.isPlaying = false
	a.outputVolume = 0
	a.scrobbleSubmitted = false
	a.nowPlayingSubmitted = false
	a.queue = playback.NewQueue()
	a.refreshQueueLocked()
	a.positionMS = 0
	a.durationMS = 0
	a.fraction = 0
	_ = a.Cfg.Update(func(cfg *config.Config) {
		cfg.LastQueue = nil
		cfg.LastTrack = 0
	})
	if wasSettings {
		a.route = RouteState{Name: "settings", Title: "Settings"}
		a.recordHistoryLocked("settings")
	} else {
		a.route = RouteState{Name: "home", Title: "Home"}
		a.history = nil
		a.historyIndex = -1
		a.recordHistoryLocked("home")
	}
	a.startPrefetchLocked()
	a.loadHomeLocked()
	a.syncMPRISLocked()
}

func (a *App) restorePlaybackStateLocked() {
	if a.Cfg == nil || a.queue == nil {
		return
	}
	cfg := a.Cfg.View()
	mode := ParseRepeatMode(cfg.Repeat)
	if len(cfg.LastQueue) > 0 {
		a.queue.Restore(cfg.LastQueue, cfg.LastTrack, cfg.Shuffle, mode)
		a.refreshQueueLocked()
		if song, ok := a.queue.Current(); ok {
			current := song
			a.currentSong = &current
			a.trackLoaded = false
			a.isPlaying = false
			a.resetTrackTrackingLocked()
			a.outputVolume = 0
			if a.player != nil {
				a.player.SetVolume(0)
			}
			a.positionMS = 0
			a.durationMS = int64(current.Duration) * 1000
			a.fraction = 0
			a.setNoteLocked(a.serverLabelLocked())
			a.syncMPRISLocked()
			return
		}
	}
	a.queue.SetShuffle(cfg.Shuffle)
	a.queue.SetRepeat(mode)
	a.updatePlaybackOptionsLocked()
	a.refreshQueueLocked()
}

func RepeatModeName(mode playback.RepeatMode) string {
	switch mode {
	case playback.RepeatAll:
		return "all"
	case playback.RepeatOne:
		return "one"
	default:
		return "off"
	}
}

func ParseRepeatMode(value string) playback.RepeatMode {
	switch value {
	case "all":
		return playback.RepeatAll
	case "one":
		return playback.RepeatOne
	default:
		return playback.RepeatOff
	}
}

func (a *App) persistPlaybackPrefsLocked() {
	_ = a.Cfg.Update(func(cfg *config.Config) {
		cfg.Shuffle = a.queue.Shuffle()
		cfg.Repeat = RepeatModeName(a.queue.Repeat())
	})
}

func (a *App) persistPlaybackStateLocked() {
	ordered := a.queue.Ordered()
	pos := a.queue.Position()
	for _, song := range ordered {
		if strings.TrimSpace(song.PreviewURL) != "" {
			// Preview addresses expire; don't restore a broken catalogue queue.
			return
		}
	}
	if len(ordered) > 500 {
		ordered = ordered[:500]
		if pos >= 500 {
			pos = 499
		}
	}
	_ = a.Cfg.Update(func(cfg *config.Config) {
		cfg.Shuffle = a.queue.Shuffle()
		cfg.Repeat = RepeatModeName(a.queue.Repeat())
		cfg.LastQueue = ordered
		cfg.LastTrack = pos
	})
}

func (a *App) updatePlaybackOptionsLocked() {
	a.persistPlaybackPrefsLocked()
	a.syncMPRISLocked()
}

func (a *App) SetShuffle(on bool) {
	a.mu.Lock()
	a.queue.SetShuffle(on)
	a.refreshQueueLocked()
	a.updatePlaybackOptionsLocked()
	a.mu.Unlock()
}

func (a *App) ToggleShuffle() {
	a.mu.Lock()
	a.queue.SetShuffle(!a.queue.Shuffle())
	a.refreshQueueLocked()
	a.updatePlaybackOptionsLocked()
	a.mu.Unlock()
}

func (a *App) CycleRepeat() {
	a.mu.Lock()
	switch a.queue.Repeat() {
	case playback.RepeatOff:
		a.queue.SetRepeat(playback.RepeatAll)
	case playback.RepeatAll:
		a.queue.SetRepeat(playback.RepeatOne)
	default:
		a.queue.SetRepeat(playback.RepeatOff)
	}
	a.updatePlaybackOptionsLocked()
	a.mu.Unlock()
}

func (a *App) SetLoopStatus(status string) {
	a.mu.Lock()
	var mode playback.RepeatMode
	switch status {
	case "Track":
		mode = playback.RepeatOne
	case "Playlist":
		mode = playback.RepeatAll
	default:
		mode = playback.RepeatOff
	}
	a.queue.SetRepeat(mode)
	a.updatePlaybackOptionsLocked()
	a.mu.Unlock()
}

func (a *App) QueuePlayAt(idx int) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if _, ok := a.queue.PlayAt(idx); ok {
		a.playCurrentLocked()
		a.refreshQueueLocked()
		a.persistPlaybackStateLocked()
	}
}
