package appcore

import (
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/discordrpc"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

func (a *App) startDiscord() {
	cfg := a.Cfg.View()
	if !cfg.DiscordEnabled {
		return
	}
	id := strings.TrimSpace(cfg.DiscordClientID)
	if id == "" {
		id = discordrpc.DefaultApplicationID
	}
	c := discordrpc.New(id)
	c.Start()
	a.discord = c
}

// SetDiscordEnabled turns Discord Rich Presence on/off and is also the
// persisted Incognito Mode toggle used by the server picker. Disabling it
// enables Incognito Mode: Discord RPC stops, the current track is excluded
// from scrobbling/history, and future plays skip all listening tracking and
// external scrobbling integrations. The preference is stored in config.
func (a *App) SetDiscordEnabled(enabled bool) {
	_ = a.Cfg.Update(func(cfg *config.Config) { cfg.DiscordEnabled = enabled })
	var old *discordrpc.Client
	a.mu.Lock()
	if !enabled {
		old = a.discord
		a.discord = nil
		a.discordActive = false
		a.discordSongKey = ""
		a.discordPlaying = false
		a.discordDurationMS = 0
		a.discordLastPosMS = 0
		a.discordLastSent = time.Time{}
		a.suppressCurrentTrackTrackingLocked()
	} else {
		if a.discord == nil {
			a.startDiscord()
		}
		a.syncDiscordLocked()
	}
	a.mu.Unlock()
	if old != nil {
		old.Close()
	}
}

func truncateDiscordText(s string, limit int) string {
	runes := []rune(s)
	if len(runes) <= limit {
		return s
	}
	if limit <= 0 {
		return ""
	}
	return string(runes[:limit-1]) + "…"
}

func (a *App) discordCoverURLLocked(song subsonic.Song) string {
	if a.client == nil {
		return ""
	}
	coverID := CoverIDForSong(song)
	if coverID == "" {
		return ""
	}
	if a.discordArtKey != coverID {
		a.discordArtKey = coverID
		if raw, err := a.client.CoverArtURL(coverID, 320); err == nil {
			a.discordArtURL = raw
		} else {
			a.discordArtURL = ""
		}
	}
	return a.discordArtURL
}

func abs64(v int64) int64 {
	if v < 0 {
		return -v
	}
	return v
}

// syncDiscordLocked keeps Discord Rich Presence in step with playback.
// Updates are coalesced and rate-limited; the slow tick refreshes timestamps.
func (a *App) syncDiscordLocked() {
	if a.discord == nil {
		return
	}
	cfg := a.Cfg.View()
	if !cfg.DiscordEnabled {
		if a.discordActive {
			a.discord.Clear()
			a.discordActive = false
			a.discordSongKey = ""
		}
		return
	}
	clear := func() {
		if a.discordActive {
			a.discord.Clear()
			a.discordActive = false
			a.discordSongKey = ""
			a.discordLastSent = time.Time{}
		}
	}
	if a.currentSong == nil || !a.trackLoaded {
		clear()
		return
	}
	// Stopped (end of queue / track error) has no activity; paused keeps a
	// paused card, just like Feishin.
	if !a.isPlaying && a.player != nil && a.player.State() == 1 {
		clear()
		return
	}
	song := *a.currentSong
	pos := a.currentPositionMSLocked()
	if pos < 0 {
		pos = 0
	}
	dur := int64(song.Duration) * 1000
	if dur <= 0 && a.player != nil {
		dur = a.player.DurationMS()
	}
	now := time.Now()
	playing := a.isPlaying
	need := !a.discordActive || a.discordSongKey != song.ID || a.discordPlaying != playing || a.discordDurationMS != dur
	if abs64(pos-a.discordLastPosMS) > 2000 {
		need = true
	}
	if now.Sub(a.discordLastSent) >= 15*time.Second {
		need = true
	}
	if !need {
		return
	}
	title := strings.TrimSpace(song.Title)
	if title == "" {
		title = "Unknown title"
	}
	artist := strings.TrimSpace(song.Artist)
	if artist == "" {
		artist = "Unknown artist"
	}
	album := strings.TrimSpace(song.Album)
	if album == "" {
		album = title
	}
	art := a.discordCoverURLLocked(song)
	if art == "" {
		art = "icon"
	}
	smallImage, smallText := "paused", "Paused"
	if playing {
		smallImage, smallText = "playing", "Playing"
	}
	act := discordrpc.Activity{
		Details:           truncateDiscordText(title, 127),
		State:             truncateDiscordText(artist, 127),
		LargeImage:        art,
		LargeImageText:    truncateDiscordText(album, 127),
		SmallImage:        smallImage,
		SmallImageText:    smallText,
		Type:              2, // Listening
		StatusDisplayType: 2, // Details
	}
	if playing && dur > 0 {
		start := now.UnixMilli() - pos
		act.StartTimestampMS = start
		act.EndTimestampMS = start + dur
	}
	a.discord.SetActivity(act)
	a.discordActive = true
	a.discordSongKey = song.ID
	a.discordPlaying = playing
	a.discordDurationMS = dur
	a.discordLastPosMS = pos
	a.discordLastSent = now
}
