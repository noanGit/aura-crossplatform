package appcore

import (
	"math"
	"strings"

	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/secrets"
)

func normalizeStreamQuality(quality string) (string, int) {
	switch strings.ToLower(strings.TrimSpace(quality)) {
	case "low":
		return "low", 128
	case "medium":
		return "medium", 192
	case "lossless":
		return "lossless", 0
	case "high":
		return "high", 320
	default:
		return "high", 320
	}
}

func normalizeDownloadQuality(quality string) string {
	switch strings.ToLower(strings.TrimSpace(quality)) {
	case "low", "medium", "high", "lossless":
		return strings.ToLower(strings.TrimSpace(quality))
	default:
		return "high"
	}
}

func downloadQualityBitRate(quality string) int {
	switch normalizeDownloadQuality(quality) {
	case "low":
		return 128
	case "medium":
		return 256
	case "lossless":
		return 0
	default:
		return 320
	}
}

func clampLyricsOffset(v float64) float64 {
	if math.IsNaN(v) || math.IsInf(v, 0) {
		return 0
	}
	if v < -2 {
		v = -2
	}
	if v > 2 {
		v = 2
	}
	return v
}

func normalizeLyricsOffset(v float64) float64 {
	v = clampLyricsOffset(v)
	return math.Round(v*10) / 10
}

func normalizeCacheMaxSizeMB(mb int) int {
	if mb < 512 {
		return 512
	}
	if mb > 8192 {
		return 8192
	}
	return mb
}

func normalizeHomeSectionOrder(order []string) []string {
	valid := make(map[string]bool, len(config.DefaultHomeSectionOrder))
	for _, id := range config.DefaultHomeSectionOrder {
		valid[id] = true
	}
	seen := make(map[string]bool, len(order))
	out := make([]string, 0, len(config.DefaultHomeSectionOrder))
	for _, raw := range order {
		id := strings.TrimSpace(raw)
		if id == "" || !valid[id] || seen[id] {
			continue
		}
		seen[id] = true
		out = append(out, id)
	}
	for _, id := range config.DefaultHomeSectionOrder {
		if !seen[id] {
			seen[id] = true
			out = append(out, id)
		}
	}
	return out
}

func normalizeGenreList(items []string) []string {
	if len(items) == 0 {
		return nil
	}
	seen := make(map[string]bool, len(items))
	out := make([]string, 0, len(items))
	for _, raw := range items {
		name := strings.TrimSpace(raw)
		if name == "" {
			continue
		}
		key := strings.ToLower(name)
		if seen[key] {
			continue
		}
		seen[key] = true
		out = append(out, name)
	}
	if len(out) == 0 {
		return nil
	}
	return out
}

func normalizeFolderIDs(ids []int) []int {
	if len(ids) == 0 {
		return []int{}
	}
	seen := make(map[int]bool, len(ids))
	out := make([]int, 0, len(ids))
	for _, id := range ids {
		if id < 0 || seen[id] {
			continue
		}
		seen[id] = true
		out = append(out, id)
	}
	return out
}

func normalizeMixPreferences(prefs config.MixPreferences) config.MixPreferences {
	switch {
	case prefs.Length <= 0:
		prefs.Length = 50
	case prefs.Length <= 25:
		prefs.Length = 25
	case prefs.Length <= 50:
		prefs.Length = 50
	default:
		prefs.Length = 100
	}
	prefs.Genres = normalizeGenreList(prefs.Genres)
	prefs.ExcludedGenres = normalizeGenreList(prefs.ExcludedGenres)
	return prefs
}

// SaveWindowState persists the last windowed size (in dp) and window mode so
// the next launch restores the same window geometry.
func (a *App) SaveWindowState(width, height int, mode string) error {
	mode = config.NormalizeWindowMode(mode)
	if width <= 0 || height <= 0 {
		snap := a.Cfg.View()
		width, height = snap.WindowWidth, snap.WindowHeight
	}
	return a.Cfg.Update(func(c *config.Config) {
		c.WindowWidth = width
		c.WindowHeight = height
		c.WindowMode = mode
	})
}

func (a *App) SetAppearance(mode string) {
	mode = strings.ToLower(strings.TrimSpace(mode))
	switch mode {
	case "system", "light", "dark":
	default:
		mode = "dark"
	}
	_ = a.Cfg.Update(func(c *config.Config) { c.Appearance = mode })
}

func (a *App) SetStreamQuality(quality string) {
	q, bitRate := normalizeStreamQuality(quality)
	_ = a.Cfg.Update(func(c *config.Config) {
		c.StreamQuality = q
		c.MaxBitRate = bitRate
	})
}

func (a *App) SetReplayGain(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) { c.ReplayGain = on })
	a.mu.Lock()
	if a.player != nil {
		a.setOutputVolumeLocked(a.outputVolume)
	}
	a.mu.Unlock()
}

func (a *App) SetScrobbleEnabled(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) { c.ScrobbleEnabled = on })
}

func (a *App) SetScrobbleThreshold(threshold float64) {
	if math.IsNaN(threshold) || math.IsInf(threshold, 0) {
		threshold = 0.5
	}
	threshold = clamp01(threshold)
	_ = a.Cfg.Update(func(c *config.Config) { c.ScrobbleThreshold = threshold })
}

func (a *App) SetBetaKaraokeLyrics(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) { c.BetaKaraokeLyrics = on })
}

func (a *App) SetLyricsOffset(offset float64) {
	offset = normalizeLyricsOffset(offset)
	_ = a.Cfg.Update(func(c *config.Config) { c.LyricsOffset = offset })
	a.mu.Lock()
	if a.currentSong != nil && a.player != nil {
		a.updateLyricsTimeLocked(a.currentPositionMSLocked())
	}
	a.mu.Unlock()
}

func (a *App) StepLyricsOffset(delta float64) {
	_ = a.Cfg.Update(func(c *config.Config) {
		c.LyricsOffset = normalizeLyricsOffset(c.LyricsOffset + delta)
	})
	a.mu.Lock()
	if a.currentSong != nil && a.player != nil {
		a.updateLyricsTimeLocked(a.currentPositionMSLocked())
	}
	a.mu.Unlock()
}

func (a *App) SetBetaFeaturesEnabled(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) { c.BetaFeaturesEnabled = on })
}

func (a *App) SetDownloadQuality(quality string) {
	q := normalizeDownloadQuality(quality)
	_ = a.Cfg.Update(func(c *config.Config) { c.DownloadQuality = q })
}

func (a *App) SetOfflineMode(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) { c.OfflineMode = on })
	a.mu.Lock()
	if on {
		if a.prefetchCancel != nil {
			a.prefetchCancel()
			a.prefetchCancel = nil
		}
		a.prefetchSeq.Add(1)
		a.prefetchStarted = false
		a.homeSeq++
		a.home.Loading = false
		a.setNoteLocked("Offline mode enabled.")
	} else {
		if a.connected && a.client != nil {
			a.loadHomeLocked()
			a.startPrefetchLocked()
		}
		a.setNoteLocked("Offline mode disabled.")
	}
	a.mu.Unlock()
}

func (a *App) SetHomeTitleStyle(style string) {
	style = strings.ToLower(strings.TrimSpace(style))
	switch style {
	case "server", "home", "custom", "none":
	default:
		style = "server"
	}
	_ = a.Cfg.Update(func(c *config.Config) { c.HomeTitleStyle = style })
}

func (a *App) SetHomeCustomTitle(text string) {
	text = strings.TrimSpace(text)
	_ = a.Cfg.Update(func(c *config.Config) { c.HomeCustomTitle = text })
}

func (a *App) SetShowStatsOnHome(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) { c.ShowStatsOnHome = on })
}

func (a *App) SetHomeSectionOrder(order []string) {
	normalized := normalizeHomeSectionOrder(order)
	_ = a.Cfg.Update(func(c *config.Config) {
		c.HomeSectionOrder = append([]string(nil), normalized...)
	})
}

func (a *App) MoveHomeSection(id string, delta int) {
	if delta == 0 {
		return
	}
	_ = a.Cfg.Update(func(c *config.Config) {
		order := normalizeHomeSectionOrder(c.HomeSectionOrder)
		index := -1
		for i, section := range order {
			if section == id {
				index = i
				break
			}
		}
		if index < 0 {
			c.HomeSectionOrder = order
			return
		}
		target := index + delta
		if target < 0 {
			target = 0
		}
		if target >= len(order) {
			target = len(order) - 1
		}
		if target == index {
			c.HomeSectionOrder = order
			return
		}
		item := order[index]
		order = append(order[:index], order[index+1:]...)
		order = append(order, "")
		copy(order[target+1:], order[target:])
		order[target] = item
		c.HomeSectionOrder = order
	})
}

func (a *App) ResetHomeSectionOrder() {
	order := append([]string(nil), config.DefaultHomeSectionOrder...)
	_ = a.Cfg.Update(func(c *config.Config) { c.HomeSectionOrder = order })
}

func (a *App) SetCoverSize(size string) {
	size = strings.ToLower(strings.TrimSpace(size))
	switch size {
	case "small", "medium", "large":
	default:
		size = "large"
	}
	_ = a.Cfg.Update(func(c *config.Config) { c.CoverSize = size })
}

func (a *App) SetWrappedShowOnHome(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) { c.WrappedShowOnHome = on })
}

func (a *App) SetRadarEnabled(on bool) {
	_ = a.Cfg.Update(func(c *config.Config) { c.RadarEnabled = on })
	a.mu.Lock()
	if !on {
		a.radarSeq++
		a.radar.Loading = false
		a.radar.Error = ""
	} else if a.route.Name == "radar" {
		a.loadRadarLocked(false)
	}
	a.mu.Unlock()
}

func (a *App) SetMixPreferences(prefs config.MixPreferences) {
	normalized := normalizeMixPreferences(prefs)
	_ = a.Cfg.Update(func(c *config.Config) {
		c.MixPreferences = normalized
	})
	a.mu.Lock()
	a.mixesReady = false
	if a.route.Name == "made" && a.songsLoaded {
		a.generateMixesLocked()
	}
	a.mu.Unlock()
}

func (a *App) SetSlskdSettings(host string, port int, username, password string) {
	host = strings.TrimSpace(host)
	if host == "" {
		host = "127.0.0.1"
	}
	if port == 0 {
		port = 5030
	}
	if port < 1 {
		port = 1
	}
	if port > 65535 {
		port = 65535
	}
	username = strings.TrimSpace(username)
	if username == "" {
		username = "slskd"
	}
	if password != "" {
		secret := a.Secrets.Get(secrets.GlobalKey)
		secret.SlskdPassword = password
		_ = a.Secrets.Set(secrets.GlobalKey, secret)
	}
	_ = a.Cfg.Update(func(c *config.Config) {
		c.ExternalServiceURL = host
		c.ExternalServicePort = port
		c.SlskdUsername = username
	})
	a.mu.Lock()
	a.setNoteLocked("Developer settings saved.")
	a.mu.Unlock()
}

func (a *App) SetListenBrainzUsername(name string) {
	name = strings.TrimSpace(name)
	_ = a.Cfg.Update(func(c *config.Config) { c.ListenBrainzUsername = name })
}

func (a *App) SetLyricsServerSettings(enabled bool, address, user, password string) {
	address = strings.TrimSpace(address)
	user = strings.TrimSpace(user)
	if password != "" {
		secret := a.Secrets.Get(secrets.GlobalKey)
		secret.LyricsServerPassword = password
		_ = a.Secrets.Set(secrets.GlobalKey, secret)
	}
	_ = a.Cfg.Update(func(c *config.Config) {
		c.LyricsServerEnabled = enabled
		c.LyricsServerAddress = address
		c.LyricsServerUser = user
	})
}
