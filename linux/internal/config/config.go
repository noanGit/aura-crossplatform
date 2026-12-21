package config

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"

	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

type Paths struct {
	ConfigDir    string
	DataDir      string
	CacheDir     string
	DownloadsDir string
	LyricsDir    string
	CoverDir     string
	ConfigFile   string
	SecretsFile  string
}

func xdgDir(env, fallback string) string {
	if v := os.Getenv(env); v != "" {
		return v
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return fallback
	}
	return filepath.Join(home, fallback)
}

func DefaultPaths() Paths {
	configRoot := xdgDir("XDG_CONFIG_HOME", ".config")
	dataRoot := xdgDir("XDG_DATA_HOME", ".local/share")
	cacheRoot := xdgDir("XDG_CACHE_HOME", ".cache")
	if runtime.GOOS == "windows" {
		// Keep XDG overrides working for portable/test setups, but default to
		// native Windows locations otherwise.
		if v := os.Getenv("XDG_CONFIG_HOME"); v != "" {
			configRoot = v
		} else if dir, err := os.UserConfigDir(); err == nil {
			configRoot = dir
		}
		if v := os.Getenv("XDG_DATA_HOME"); v != "" {
			dataRoot = v
		} else if dir, err := os.UserConfigDir(); err == nil {
			dataRoot = dir
		}
		if v := os.Getenv("XDG_CACHE_HOME"); v != "" {
			cacheRoot = v
		} else if dir, err := os.UserCacheDir(); err == nil {
			cacheRoot = dir
		}
	}
	configDir := filepath.Join(configRoot, "aura")
	dataDir := filepath.Join(dataRoot, "aura")
	cacheDir := filepath.Join(cacheRoot, "aura")
	return Paths{
		ConfigDir:    configDir,
		DataDir:      dataDir,
		CacheDir:     cacheDir,
		DownloadsDir: filepath.Join(dataDir, "downloads"),
		LyricsDir:    filepath.Join(dataDir, "lyrics-overrides"),
		CoverDir:     filepath.Join(cacheDir, "covers"),
		ConfigFile:   filepath.Join(configDir, "config.json"),
		SecretsFile:  filepath.Join(configDir, "secrets.json"),
	}
}

func (p Paths) Ensure() error {
	for _, dir := range []string{p.ConfigDir, p.DataDir, p.CacheDir, p.DownloadsDir, p.LyricsDir, p.CoverDir} {
		if err := os.MkdirAll(dir, 0o700); err != nil {
			return err
		}
	}
	return nil
}

type MixPreferences struct {
	TimeOfDay      bool     `json:"time_of_day"`
	MoodChill      bool     `json:"mood_chill"`
	MoodFocus      bool     `json:"mood_focus"`
	MoodFeelGood   bool     `json:"mood_feel_good"`
	MoodEnergy     bool     `json:"mood_energy"`
	GenreMixes     bool     `json:"genre_mixes"`
	Discover       bool     `json:"discover"`
	Genres         []string `json:"genres,omitempty"`
	ExcludedGenres []string `json:"excluded_genres,omitempty"`
	Length         int      `json:"length"`
}

func DefaultMixPreferences() MixPreferences {
	return MixPreferences{
		TimeOfDay:    true,
		MoodChill:    true,
		MoodFocus:    true,
		MoodFeelGood: true,
		MoodEnergy:   true,
		GenreMixes:   true,
		Discover:     true,
		Length:       50,
	}
}

const (
	WindowModeWindowed   = "windowed"
	WindowModeMaximized  = "maximized"
	WindowModeFullscreen = "fullscreen"
)

func NormalizeWindowMode(mode string) string {
	switch strings.ToLower(strings.TrimSpace(mode)) {
	case WindowModeMaximized:
		return WindowModeMaximized
	case WindowModeFullscreen:
		return WindowModeFullscreen
	default:
		return WindowModeWindowed
	}
}

var DefaultHomeSectionOrder = []string{
	"favoriteArtists",
	"favoriteSongs",
	"recentlyAdded",
	"recentlyPlayed",
	"frequentlyPlayed",
	"randomAlbums",
}

type Config struct {
	CurrentServer          string            `json:"current_server,omitempty"`
	Servers                []subsonic.Server `json:"servers"`
	Volume                 float64           `json:"volume"`
	Accent                 string            `json:"accent"`
	Appearance             string            `json:"appearance"`
	Motion                 string            `json:"motion"`
	Language               string            `json:"language"`
	StreamQuality          string            `json:"stream_quality,omitempty"`
	MaxBitRate             int               `json:"max_bitrate"`
	Shuffle                bool              `json:"shuffle"`
	Repeat                 string            `json:"repeat,omitempty"`
	FadeMS                 int               `json:"fade_ms"`
	Crossfade              bool              `json:"crossfade"`
	CrossfadeSec           int               `json:"crossfade_sec"`
	LastQueue              []subsonic.Song   `json:"last_queue,omitempty"`
	LastTrack              int               `json:"last_track,omitempty"`
	ReplayGain             bool              `json:"replay_gain"`
	ScrobbleEnabled        bool              `json:"scrobble_enabled"`
	ScrobbleThreshold      float64           `json:"scrobble_threshold"`
	BetaKaraokeLyrics      bool              `json:"beta_karaoke_lyrics"`
	LyricsOffset           float64           `json:"lyrics_offset"`
	DownloadQuality        string            `json:"download_quality,omitempty"`
	OfflineMode            bool              `json:"offline_mode,omitempty"`
	CacheEnabled           bool              `json:"cache_enabled"`
	CacheMaxSizeMB         int               `json:"cache_max_size_mb"`
	BetaFeaturesEnabled    bool              `json:"beta_features_enabled,omitempty"`
	ExternalServiceURL     string            `json:"external_service_url,omitempty"`
	ExternalServicePort    int               `json:"external_service_port,omitempty"`
	SlskdUsername          string            `json:"slskd_username,omitempty"`
	LastfmUsername         string            `json:"lastfm_username,omitempty"`
	ListenBrainzUsername   string            `json:"listenbrainz_username,omitempty"`
	WrappedShowOnHome      bool              `json:"wrapped_show_on_home,omitempty"`
	RadarEnabled           bool              `json:"radar_enabled"`
	HomeTitleStyle         string            `json:"home_title_style,omitempty"`
	HomeCustomTitle        string            `json:"home_custom_title,omitempty"`
	ShowStatsOnHome        bool              `json:"show_stats_on_home"`
	HomeSectionOrder       []string          `json:"home_section_order,omitempty"`
	SelectedMusicFolderIDs []int             `json:"selected_music_folder_ids,omitempty"`
	CoverSize              string            `json:"cover_size,omitempty"`
	MixPreferences         MixPreferences    `json:"mix_preferences"`
	LyricsServerEnabled    bool              `json:"lyrics_server_enabled,omitempty"`
	LyricsServerAddress    string            `json:"lyrics_server_address,omitempty"`
	LyricsServerUser       string            `json:"lyrics_server_user,omitempty"`
	// DiscordEnabled is kept for backwards compatibility and doubles as the
	// persisted Incognito Mode toggle: false means Incognito Mode is active.
	DiscordEnabled  bool      `json:"discord_enabled"`
	DiscordClientID string    `json:"discord_client_id,omitempty"`
	EQPreset        string    `json:"eq_preset,omitempty"`
	EQCustomBands   []float64 `json:"eq_custom_bands,omitempty"`
	WindowWidth     int       `json:"window_width,omitempty"`
	WindowHeight    int       `json:"window_height,omitempty"`
	WindowMode      string    `json:"window_mode,omitempty"`
}

// IncognitoEnabled reports whether Incognito Mode is active. The legacy
// DiscordEnabled field is the single persisted toggle so existing configs and
// UI continue to work: false means Incognito Mode is on.
func (c Config) IncognitoEnabled() bool { return !c.DiscordEnabled }

func Default() Config {
	return Config{
		Volume:              1,
		Accent:              "#FF2E54",
		Appearance:          "dark",
		Motion:              "standard",
		Language:            "",
		StreamQuality:       "high",
		MaxBitRate:          320,
		Repeat:              "off",
		FadeMS:              50,
		CrossfadeSec:        3,
		ScrobbleEnabled:     true,
		ScrobbleThreshold:   0.5,
		BetaKaraokeLyrics:   true,
		DownloadQuality:     "high",
		CacheEnabled:        true,
		CacheMaxSizeMB:      2048,
		ExternalServiceURL:  "127.0.0.1",
		ExternalServicePort: 5030,
		SlskdUsername:       "slskd",
		RadarEnabled:        true,
		HomeTitleStyle:      "server",
		ShowStatsOnHome:     true,
		HomeSectionOrder:    append([]string(nil), DefaultHomeSectionOrder...),
		CoverSize:           "large",
		MixPreferences:      DefaultMixPreferences(),
		DiscordEnabled:      true,
		EQPreset:            EqualizerDefaultPreset,
		EQCustomBands:       []float64{0, 0, 0, 0, 0},
		WindowWidth:         1440,
		WindowHeight:        900,
		WindowMode:          WindowModeWindowed,
	}
}

func normalizeHomeSectionOrder(order []string) []string {
	valid := make(map[string]bool, len(DefaultHomeSectionOrder))
	for _, id := range DefaultHomeSectionOrder {
		valid[id] = true
	}
	seen := make(map[string]bool, len(order))
	out := make([]string, 0, len(DefaultHomeSectionOrder))
	for _, id := range order {
		if !valid[id] || seen[id] {
			continue
		}
		seen[id] = true
		out = append(out, id)
	}
	for _, id := range DefaultHomeSectionOrder {
		if !seen[id] {
			seen[id] = true
			out = append(out, id)
		}
	}
	return out
}

func normalizeConfig(c *Config) {
	c.HomeSectionOrder = normalizeHomeSectionOrder(c.HomeSectionOrder)
	if c.WindowWidth <= 0 {
		c.WindowWidth = Default().WindowWidth
	}
	if c.WindowHeight <= 0 {
		c.WindowHeight = Default().WindowHeight
	}
	c.WindowMode = NormalizeWindowMode(c.WindowMode)
	if c.MixPreferences.Length <= 0 {
		c.MixPreferences.Length = DefaultMixPreferences().Length
	}
	c.EQPreset = NormalizeEQPreset(c.EQPreset)
	c.EQCustomBands = NormalizeEQGains(c.EQCustomBands)
}

type Store struct {
	paths Paths
	mu    sync.Mutex
	cfg   Config

	view        Config
	viewVersion uint64
	version     uint64
	viewValid   bool
}

func Open(paths Paths) (*Store, error) {
	if err := paths.Ensure(); err != nil {
		return nil, err
	}
	s := &Store{paths: paths, cfg: Default()}
	data, err := os.ReadFile(paths.ConfigFile)
	if err == nil {
		decoded := Default()
		if err := json.Unmarshal(data, &decoded); err != nil {
			return nil, err
		}
		normalizeConfig(&decoded)
		s.cfg = decoded
	} else if !errors.Is(err, os.ErrNotExist) {
		return nil, err
	}
	return s, nil
}

func (s *Store) Paths() Paths {
	return s.paths
}

func cloneStrings(in []string) []string {
	if in == nil {
		return nil
	}
	return append([]string(nil), in...)
}

func cloneInts(in []int) []int {
	if in == nil {
		return nil
	}
	return append([]int(nil), in...)
}

func (s *Store) snapshotLocked() Config {
	out := s.cfg
	out.Servers = append([]subsonic.Server(nil), s.cfg.Servers...)
	out.LastQueue = append([]subsonic.Song(nil), s.cfg.LastQueue...)
	out.HomeSectionOrder = cloneStrings(s.cfg.HomeSectionOrder)
	out.EQCustomBands = append([]float64(nil), s.cfg.EQCustomBands...)
	out.SelectedMusicFolderIDs = cloneInts(s.cfg.SelectedMusicFolderIDs)
	out.MixPreferences.Genres = cloneStrings(s.cfg.MixPreferences.Genres)
	out.MixPreferences.ExcludedGenres = cloneStrings(s.cfg.MixPreferences.ExcludedGenres)
	normalizeConfig(&out)
	return out
}

// Snapshot returns a deep copy of the configuration. Callers may mutate the
// returned slices without affecting the store.
func (s *Store) Snapshot() Config {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.snapshotLocked()
}

// View returns an immutable cached view of the configuration for hot paths
// such as the per-frame application snapshot. Callers must not mutate the
// returned slices. A new view is built only after a config update.
func (s *Store) View() Config {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.viewValid && s.viewVersion == s.version {
		return s.view
	}
	s.view = s.snapshotLocked()
	s.viewVersion = s.version
	s.viewValid = true
	return s.view
}

func (s *Store) Update(fn func(*Config)) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	fn(&s.cfg)
	normalizeConfig(&s.cfg)
	s.version++
	s.viewValid = false
	return s.writeLocked()
}

// UpdateMemory applies a change without writing config.json. It is used while
// dragging an equalizer band; call Update with a no-op to persist it on release.
func (s *Store) UpdateMemory(fn func(*Config)) {
	s.mu.Lock()
	fn(&s.cfg)
	normalizeConfig(&s.cfg)
	s.version++
	s.viewValid = false
	s.mu.Unlock()
}

func (s *Store) writeLocked() error {
	data, err := json.MarshalIndent(s.cfg, "", "  ")
	if err != nil {
		return err
	}
	return atomicWrite(s.paths.ConfigFile, data, 0o600)
}

func (s *Store) CurrentServer() (subsonic.Server, bool) {
	cfg := s.Snapshot()
	for _, srv := range cfg.Servers {
		if srv.ID == cfg.CurrentServer {
			return srv, true
		}
	}
	if len(cfg.Servers) > 0 {
		return cfg.Servers[0], true
	}
	return subsonic.Server{}, false
}

func atomicWrite(path string, data []byte, perm os.FileMode) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".tmp-*")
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
