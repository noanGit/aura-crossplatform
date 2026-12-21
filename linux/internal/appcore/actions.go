package appcore

import (
	"context"
	"math"
	"net/url"
	"path/filepath"
	"runtime"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/audio"
	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/downloads"
	"github.com/noanGit/aura-crossplatform/linux/internal/playback"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

func localFileURL(path string) string {
	if abs, err := filepath.Abs(path); err == nil {
		path = abs
	}
	slash := filepath.ToSlash(path)
	if runtime.GOOS == "windows" && !strings.HasPrefix(slash, "/") {
		slash = "/" + slash
	}
	u := &url.URL{Scheme: "file", Path: slash}
	return u.String()
}

func (a *App) localFileForSongLocked(songID string) (string, bool) {
	if a.downloads == nil || songID == "" {
		return "", false
	}
	return a.downloads.LocalPath(songID)
}

func (a *App) songStreamLocked(song subsonic.Song, timeOffset int) (string, map[string]string, error) {
	if timeOffset <= 0 {
		if path, ok := a.localFileForSongLocked(song.ID); ok {
			return localFileURL(path), nil, nil
		}
	}
	if preview := strings.TrimSpace(song.PreviewURL); preview != "" {
		return preview, nil, nil
	}
	cfg := a.Cfg.View()
	if cfg.OfflineMode {
		return "", nil, errOfflineNotDownloaded
	}
	if a.client == nil {
		return "", nil, errNotConnected
	}
	format := streamFormatForSong(song, cfg)
	maxBitRate := cfg.MaxBitRate
	if format == "raw" {
		maxBitRate = 0
	}
	rawURL, err := a.client.StreamURLAt(song.ID, maxBitRate, format, timeOffset)
	if err != nil {
		return "", nil, err
	}
	return rawURL, a.client.Headers(), nil
}

func (a *App) fadeDurationLocked() time.Duration {
	ms := 50
	if a.Cfg != nil {
		ms = a.Cfg.View().FadeMS
	}
	if ms < 0 {
		ms = 0
	}
	if ms > 2000 {
		ms = 2000
	}
	return time.Duration(ms) * time.Millisecond
}

func (a *App) crossfadeDurationLocked() time.Duration {
	if a.Cfg == nil {
		return 0
	}
	cfg := a.Cfg.View()
	if !cfg.Crossfade || cfg.CrossfadeSec <= 0 {
		return 0
	}
	sec := cfg.CrossfadeSec
	if sec < 0 {
		sec = 0
	}
	if sec > 12 {
		sec = 12
	}
	return time.Duration(sec) * time.Second
}

func replayGainFactor(song *subsonic.Song, enabled bool) float64 {
	if !enabled || song == nil || song.ReplayGain == nil {
		return 1
	}
	gain := song.ReplayGain.TrackGain
	if gain == 0 && song.ReplayGain.AlbumGain != 0 {
		gain = song.ReplayGain.AlbumGain
	}
	if gain == 0 {
		return 1
	}
	factor := math.Pow(10, gain/20)
	if math.IsNaN(factor) || math.IsInf(factor, 0) {
		return 1
	}
	// Never boost quiet tracks above the user's volume, and keep quiet tracks
	// audible.
	if factor > 1 {
		factor = 1
	}
	if factor < 0.05 {
		factor = 0.05
	}
	return factor
}

func (a *App) replayGainFactorLocked(song *subsonic.Song) float64 {
	if a.Cfg == nil {
		return 1
	}
	return replayGainFactor(song, a.Cfg.View().ReplayGain)
}

func (a *App) setPlayerVolumeLocked(player *audio.Player, volume float64, song *subsonic.Song) {
	if player == nil {
		return
	}
	volume = clamp01(volume) * a.replayGainFactorLocked(song)
	player.SetVolume(clamp01(volume))
}

func fadeEase(t float64) float64 {
	if t < 0 {
		t = 0
	} else if t > 1 {
		t = 1
	}
	return t * t * (3 - 2*t)
}

func (a *App) setOutputVolumeLocked(v float64) {
	v = clamp01(v)
	a.outputVolume = v
	if a.player != nil {
		a.setPlayerVolumeLocked(a.player, v, a.currentSong)
	}
}

func (a *App) setUserVolumeLocked(v float64) {
	v = clamp01(v)
	a.userVolume = v
	if a.crossfadeActive {
		return
	}
	a.fadeSeq++
	if a.isPlaying {
		a.setOutputVolumeLocked(v)
	} else {
		a.setOutputVolumeLocked(0)
	}
}

func (a *App) SetUserVolume(v float64) {
	a.mu.Lock()
	a.setUserVolumeLocked(v)
	a.persistVolumeLocked(a.userVolume)
	a.syncMPRISLocked()
	a.mu.Unlock()
}

func (a *App) persistVolumeLocked(v float64) {
	if a.Cfg == nil {
		return
	}
	if math.Abs(a.lastPersistVolume-v) < 0.005 {
		return
	}
	a.lastPersistVolume = v
	_ = a.Cfg.Update(func(cfg *config.Config) { cfg.Volume = v })
}

func (a *App) startFadeLocked(to float64, dur time.Duration, done func()) {
	to = clamp01(to)
	if dur <= 0 {
		a.setOutputVolumeLocked(to)
		if done != nil {
			done()
		}
		return
	}
	from := a.outputVolume
	a.fadeSeq++
	seq := a.fadeSeq
	start := time.Now()
	go func() {
		ticker := time.NewTicker(8 * time.Millisecond)
		defer ticker.Stop()
		for {
			select {
			case <-a.stopCh:
				return
			case <-ticker.C:
			}
			a.mu.Lock()
			if seq != a.fadeSeq {
				a.mu.Unlock()
				return
			}
			t := time.Since(start).Seconds() / dur.Seconds()
			if t >= 1 {
				a.setOutputVolumeLocked(to)
				if done != nil {
					done()
				}
				a.mu.Unlock()
				return
			}
			e := fadeEase(t)
			a.setOutputVolumeLocked(from + (to-from)*e)
			a.mu.Unlock()
		}
	}()
}

func (a *App) pauseWithFadeLocked() {
	if !a.isPlaying {
		return
	}
	a.flushListenProgressLocked(a.nowTime())
	if a.crossfadeActive {
		a.cancelCrossfadeLocked()
	}
	a.isPlaying = false
	dur := a.fadeDurationLocked()
	if dur <= 0 {
		a.fadeSeq++
		a.player.Pause()
		a.setOutputVolumeLocked(0)
		return
	}
	a.startFadeLocked(0, dur, func() {
		a.player.Pause()
		a.setOutputVolumeLocked(0)
	})
}

func (a *App) resumeWithFadeLocked() {
	if a.isPlaying {
		return
	}
	a.resumeListenSessionLocked(a.nowTime())
	if a.crossfadeActive {
		a.cancelCrossfadeLocked()
	}
	a.isPlaying = true
	dur := a.fadeDurationLocked()
	if dur <= 0 {
		a.fadeSeq++
		a.player.Resume()
		a.setOutputVolumeLocked(a.userVolume)
		return
	}
	a.fadeSeq++
	a.setOutputVolumeLocked(0)
	a.player.Resume()
	a.startFadeLocked(a.userVolume, dur, nil)
}

func (a *App) cancelCrossfadeLocked() {
	if !a.crossfadeActive {
		return
	}
	a.crossfadeActive = false
	a.crossfadePrevSong = nil
	if a.crossPlayer != nil {
		a.crossPlayer.Stop()
		a.crossPlayer.SetVolume(0)
	}
	a.setOutputVolumeLocked(a.userVolume)
}

func (a *App) tickCrossfadeLocked() {
	if !a.crossfadeActive {
		return
	}
	dur := a.crossfadeDur.Seconds()
	if dur <= 0 {
		a.cancelCrossfadeLocked()
		return
	}
	t := time.Since(a.crossfadeStart).Seconds() / dur
	if t < 0 {
		t = 0
	} else if t > 1 {
		t = 1
	}
	e := fadeEase(t)
	if a.player != nil {
		a.setPlayerVolumeLocked(a.player, a.userVolume*e, a.currentSong)
	}
	if a.crossPlayer != nil {
		a.setPlayerVolumeLocked(a.crossPlayer, a.userVolume*(1-e), a.crossfadePrevSong)
	}
	a.outputVolume = a.userVolume * e
	if t >= 1 {
		if a.crossPlayer != nil {
			a.crossPlayer.Stop()
			a.crossPlayer.SetVolume(0)
		}
		a.crossfadeActive = false
		a.crossfadePrevSong = nil
		a.setOutputVolumeLocked(a.userVolume)
	}
}

func (a *App) crossfadeToNextLocked() bool {
	if a.client == nil || a.currentSong == nil {
		return false
	}
	if a.crossfadeDurationLocked() <= 0 {
		return false
	}
	prevSong := a.currentSong
	next, ok := a.queue.PeekAutoNext()
	if !ok || next.ID == a.currentSong.ID {
		return false
	}
	rawURL, headers, err := a.songStreamLocked(next, 0)
	if err != nil {
		return false
	}
	if a.crossPlayer == nil {
		a.crossPlayer = audio.New()
		a.applyEQLocked()
	}
	nextPlayer := a.crossPlayer
	nextPlayer.SetVolume(0)
	nextPlayer.SetRate(1)
	if err := nextPlayer.Play(rawURL, headers); err != nil {
		return false
	}
	advanced, ok := a.queue.AutoNext()
	if !ok || advanced.ID != next.ID {
		nextPlayer.Stop()
		return false
	}
	oldPlayer := a.player
	a.player = nextPlayer
	a.crossPlayer = oldPlayer
	a.fadeSeq++
	a.crossfadeActive = true
	a.crossfadeStart = time.Now()
	a.crossfadeDur = a.crossfadeDurationLocked()
	a.crossfadePrevSong = prevSong
	a.outputVolume = 0

	a.streamBaseMS = 0
	a.seekGraceUntil = time.Time{}
	a.positionMS = 0
	a.fraction = 0
	current := advanced
	a.currentSong = &current
	a.pitchSemitones = 0
	a.durationMS = int64(current.Duration) * 1000
	a.isPlaying = true
	a.trackLoaded = true
	a.resetTrackTrackingLocked()
	a.refreshQueueLocked()
	a.setNoteLocked(a.serverLabelLocked())
	if a.lyricsActive {
		a.loadLyricsForCurrentLocked()
	}
	a.persistPlaybackStateLocked()
	return true
}

func (a *App) maybeStartCrossfadeLocked(pos, dur int64) {
	if a.crossfadeActive || !a.isPlaying || a.currentSong == nil || a.client == nil {
		return
	}
	cfg := a.Cfg.View()
	if !cfg.Crossfade || cfg.CrossfadeSec <= 0 {
		return
	}
	if pos <= 0 || dur <= 0 {
		return
	}
	xMs := a.crossfadeDurationLocked().Milliseconds()
	remaining := dur - pos
	if remaining <= 0 || remaining > xMs {
		return
	}
	if _, ok := a.queue.PeekAutoNext(); !ok {
		return
	}
	_ = a.crossfadeToNextLocked()
}

// --- Public playback commands ---

func (a *App) PlayList(songs []subsonic.Song, start int, shuffle bool) {
	a.mu.Lock()
	a.playListLocked(songs, start, shuffle)
	a.mu.Unlock()
}

func (a *App) playListLocked(songs []subsonic.Song, start int, shuffle bool) {
	if len(songs) == 0 {
		return
	}
	a.queue.SetQueue(songs, start, shuffle)
	a.refreshQueueLocked()
	a.playCurrentLocked()
	a.persistPlaybackStateLocked()
}

func (a *App) PlayCurrent() {
	a.mu.Lock()
	a.playCurrentLocked()
	a.mu.Unlock()
}

func (a *App) playCurrentLocked() {
	song, ok := a.queue.Current()
	if !ok {
		return
	}
	a.finalizeListenSessionLocked(false, a.nowTime())
	if a.client == nil && strings.TrimSpace(song.PreviewURL) == "" {
		a.setNoteLocked("Playback error: not connected to a server")
		return
	}
	if a.crossfadeActive {
		a.cancelCrossfadeLocked()
	}
	if a.currentSong == nil || a.currentSong.ID != song.ID {
		a.resetPitchLocked()
	}
	a.fadeSeq++
	a.streamBaseMS = 0
	a.seekGraceUntil = time.Time{}
	rawURL, headers, err := a.songStreamLocked(song, 0)
	if err != nil {
		a.setNoteLocked("Playback error: " + err.Error())
		return
	}
	fadeIn := a.fadeDurationLocked()
	if fadeIn > 0 {
		a.setOutputVolumeLocked(0)
	}
	if err := a.player.Play(rawURL, headers); err != nil {
		a.setOutputVolumeLocked(a.userVolume)
		a.setNoteLocked("Playback error: " + err.Error())
		return
	}
	current := song
	a.currentSong = &current
	if fadeIn > 0 {
		a.startFadeLocked(a.userVolume, fadeIn, nil)
	} else {
		a.setOutputVolumeLocked(a.userVolume)
	}
	a.isPlaying = true
	a.trackLoaded = true
	a.positionMS = 0
	a.durationMS = int64(current.Duration) * 1000
	a.fraction = 0
	a.resetTrackTrackingLocked()
	a.refreshQueueLocked()
	a.setNoteLocked(a.serverLabelLocked())
	if a.lyricsActive {
		a.loadLyricsForCurrentLocked()
	}
	a.persistPlaybackStateLocked()
	a.syncMPRISLocked()
}

func (a *App) TogglePlay() {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.togglePlayLocked()
}

func (a *App) togglePlayLocked() {
	if a.currentSong == nil {
		if a.queue.Len() > 0 {
			if _, ok := a.queue.PlayAt(0); ok {
				a.refreshQueueLocked()
				a.playCurrentLocked()
			}
		}
		return
	}
	if !a.trackLoaded {
		a.playCurrentLocked()
		return
	}
	if a.isPlaying {
		a.pauseWithFadeLocked()
	} else {
		a.resumeWithFadeLocked()
	}
	a.syncMPRISLocked()
}

func (a *App) Pause() {
	a.mu.Lock()
	if a.isPlaying {
		a.pauseWithFadeLocked()
		a.syncMPRISLocked()
	}
	a.mu.Unlock()
}

func (a *App) Resume() {
	a.mu.Lock()
	if a.currentSong != nil {
		if !a.trackLoaded {
			a.playCurrentLocked()
		} else if !a.isPlaying {
			a.resumeWithFadeLocked()
			a.syncMPRISLocked()
		}
	}
	a.mu.Unlock()
}

func (a *App) NextTrack() {
	a.mu.Lock()
	if _, ok := a.queue.Next(); ok {
		a.playCurrentLocked()
	}
	a.mu.Unlock()
}

func (a *App) PrevTrack() {
	a.mu.Lock()
	defer a.mu.Unlock()
	if _, ok := a.queue.Previous(); ok {
		a.playCurrentLocked()
		return
	}
	if a.currentSong != nil && a.currentPositionMSLocked() > 3000 {
		a.seekSecondsLocked(0)
	}
}

func (a *App) currentPositionMSLocked() int64 {
	pos := a.player.PositionMS()
	if pos < 0 {
		pos = 0
	}
	return pos + a.streamBaseMS
}

func (a *App) SeekSeconds(seconds float64) {
	a.mu.Lock()
	a.seekSecondsLocked(seconds)
	a.mu.Unlock()
}

func isMP3Song(song subsonic.Song) bool {
	if strings.EqualFold(strings.TrimSpace(song.Suffix), "mp3") {
		return true
	}
	if strings.HasSuffix(strings.ToLower(strings.TrimSpace(song.Path)), ".mp3") {
		return true
	}
	return strings.Contains(strings.ToLower(song.ContentType), "mpeg")
}

func isFLACSong(song subsonic.Song) bool {
	if strings.EqualFold(strings.TrimSpace(song.Suffix), "flac") {
		return true
	}
	if strings.HasSuffix(strings.ToLower(strings.TrimSpace(song.Path)), ".flac") {
		return true
	}
	return strings.Contains(strings.ToLower(song.ContentType), "flac")
}

func (a *App) seekSecondsLocked(seconds float64) {
	if seconds < 0 {
		seconds = 0
	}
	now := a.nowTime()
	a.flushListenProgressLocked(now)
	if a.currentSong == nil || (a.client == nil && strings.TrimSpace(a.currentSong.PreviewURL) == "") {
		return
	}
	if strings.TrimSpace(a.currentSong.PreviewURL) != "" {
		if seconds < 0 {
			seconds = 0
		}
		if seconds > 30 {
			seconds = 30
		}
		targetMS := int64(seconds * 1000)
		a.seekTargetMS = targetMS
		a.seekStarted = now
		a.seekGraceUntil = a.seekStarted.Add(2500 * time.Millisecond)
		a.positionMS = targetMS
		if a.streamBaseMS == 0 && a.player.Seek(seconds) {
			a.syncMPRISLocked()
		}
		return
	}
	targetMS := int64(seconds * 1000)
	a.seekTargetMS = targetMS
	a.seekStarted = now
	a.seekGraceUntil = a.seekStarted.Add(2500 * time.Millisecond)
	a.positionMS = targetMS
	if _, local := a.localFileForSongLocked(a.currentSong.ID); local {
		if a.streamBaseMS == 0 && a.player.Seek(seconds) {
			a.syncMPRISLocked()
		}
		return
	}
	if a.streamBaseMS == 0 {
		if tryPlayerSeekFirst(*a.currentSong, a.Cfg.View()) && a.player.Seek(seconds) {
			a.syncMPRISLocked()
			return
		}
	}
	rawURL, headers, err := a.songStreamLocked(*a.currentSong, int(seconds))
	if err != nil {
		return
	}
	if err := a.player.Play(rawURL, headers); err != nil {
		a.setNoteLocked("Playback error: " + err.Error())
		return
	}
	a.streamBaseMS = targetMS
	if !a.isPlaying {
		a.player.Pause()
	}
	a.syncMPRISLocked()
}

func (a *App) SeekFraction(fraction float64) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.currentSong == nil {
		return
	}
	dur := int64(a.currentSong.Duration) * 1000
	if dur <= 0 {
		dur = a.player.DurationMS()
	}
	if dur <= 0 {
		return
	}
	if fraction < 0 {
		fraction = 0
	} else if fraction > 1 {
		fraction = 1
	}
	a.fraction = fraction
	targetMS := int64(fraction * float64(dur))
	a.seekSecondsLocked(float64(targetMS) / 1000)
}

func (a *App) tickLoop() {
	defer func() {
		if r := recover(); r != nil {
			reportBackgroundPanic("tickLoop", r)
		}
	}()
	ticker := time.NewTicker(50 * time.Millisecond)
	defer ticker.Stop()
	for {
		select {
		case <-a.stopCh:
			return
		case <-ticker.C:
			a.Tick()
		}
	}
}

func (a *App) Tick() {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.tickLocked()
}

func (a *App) tickLocked() {
	if a.player == nil {
		return
	}
	defer a.syncDiscordLocked()
	now := a.nowTime()
	a.syncListenSessionLocked(now)
	ev := a.player.Poll()
	switch ev.Type {
	case audio.EventEOS:
		a.handleEOSLocked(now)
		return
	case audio.EventError:
		msg := ev.Message
		if msg == "" {
			msg = "unknown error"
		}
		a.setNoteLocked("Playback error: " + msg)
		a.finalizeListenSessionLocked(false, now)
		a.isPlaying = false
		a.player.Stop()
		a.syncMPRISLocked()
		return
	}
	if a.currentSong == nil {
		return
	}
	a.tickCrossfadeLocked()
	pos := a.currentPositionMSLocked()
	dur := int64(a.currentSong.Duration) * 1000
	if dur <= 0 {
		dur = a.player.DurationMS()
	}
	if now.Before(a.seekGraceUntil) {
		elapsedMS := float64(now.Sub(a.seekStarted)/time.Millisecond) * PitchRate(a.pitchSemitones)
		expected := a.seekTargetMS + int64(math.Round(elapsedMS))
		diff := pos - expected
		if diff < 0 {
			diff = -diff
		}
		if pos >= 0 && diff <= 2000 {
			a.seekGraceUntil = time.Time{}
		} else {
			pos = expected
		}
	}
	if pos < 0 {
		pos = 0
	}
	a.positionMS = pos
	a.durationMS = dur
	frac := 0.0
	if dur > 0 {
		frac = float64(pos) / float64(dur)
		if frac < 0 {
			frac = 0
		} else if frac > 1 {
			frac = 1
		}
	}
	a.fraction = frac
	a.updateLyricsTimeLocked(pos)
	a.maybeScrobbleLocked(pos, dur)
	a.maybeStartCrossfadeLocked(pos, dur)
	a.syncMPRISLocked()
}

func (a *App) handleEOSLocked(now time.Time) {
	if a.crossfadeActive {
		a.cancelCrossfadeLocked()
	}
	a.finalizeListenSessionLocked(true, now)
	if _, ok := a.queue.AutoNext(); ok {
		a.playCurrentLocked()
		return
	}
	a.isPlaying = false
	a.player.Stop()
	a.positionMS = 0
	a.fraction = 0
	a.lyricsActiveIdx = 0
	a.syncMPRISLocked()
}

func (a *App) maybeScrobbleLocked(pos, dur int64) {
	if a.currentSong == nil || a.client == nil || dur <= 0 || strings.TrimSpace(a.currentSong.PreviewURL) != "" {
		return
	}
	cfg := a.Cfg.View()
	if !cfg.ScrobbleEnabled || cfg.OfflineMode || cfg.IncognitoEnabled() {
		return
	}
	songID := a.currentSong.ID
	client := a.client
	if songID == "" {
		return
	}
	// First moment of playback: tell the server what is playing now. With
	// submission=false the server only forwards "now playing" to Last.fm /
	// ListenBrainz; submission=true (at the scrobble threshold below) counts a
	// listen. Incognito Mode skips both so the server's recent/frequent lists
	// and external integrations stay untouched.
	if !a.nowPlayingSubmitted && a.isPlaying {
		a.nowPlayingSubmitted = true
		go func() {
			if a.incognitoEnabled() {
				return
			}
			ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
			defer cancel()
			if err := client.Scrobble(ctx, songID, false); err != nil {
				a.mu.Lock()
				if a.client == client {
					a.appendLogLocked("Now playing error: " + err.Error())
				}
				a.mu.Unlock()
			}
		}()
	}
	if a.scrobbleSubmitted {
		return
	}
	threshold := cfg.ScrobbleThreshold
	if threshold < 0 {
		threshold = 0
	} else if threshold > 1 {
		threshold = 1
	}
	if float64(pos) < threshold*float64(dur) {
		return
	}
	a.scrobbleSubmitted = true
	go func() {
		if a.incognitoEnabled() {
			return
		}
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		if err := client.Scrobble(ctx, songID, true); err != nil {
			a.mu.Lock()
			if a.client == client {
				a.appendLogLocked("Scrobble error: " + err.Error())
			}
			a.mu.Unlock()
		}
	}()
}

// --- Queue helpers ---

func (a *App) PlayNow(song subsonic.Song) {
	a.PlayList([]subsonic.Song{song}, 0, false)
}

func (a *App) QueueNext(song subsonic.Song) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.currentSong == nil {
		a.playListLocked([]subsonic.Song{song}, 0, false)
		return
	}
	a.queue.InsertNext(song)
	a.refreshQueueLocked()
	a.persistPlaybackStateLocked()
	a.setNoteLocked("Added to queue: " + song.Title)
}

func (a *App) QueueAdd(song subsonic.Song) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.currentSong == nil && a.queue.Len() == 0 {
		a.playListLocked([]subsonic.Song{song}, 0, false)
		return
	}
	a.queue.Append(song)
	a.refreshQueueLocked()
	a.persistPlaybackStateLocked()
	a.setNoteLocked("Added to queue: " + song.Title)
}

// --- Favorites / rating / radio / download ---

func (a *App) ensureFavoriteMapsLocked() {
	if a.favOverrides == nil {
		a.favOverrides = map[string]bool{}
	}
}

func setBoolOverride(in map[string]bool, key string, value bool) map[string]bool {
	out := make(map[string]bool, len(in)+1)
	for k, v := range in {
		out[k] = v
	}
	out[key] = value
	return out
}

func setIntOverride(in map[string]int, key string, value int) map[string]int {
	out := make(map[string]int, len(in)+1)
	for k, v := range in {
		out[k] = v
	}
	out[key] = value
	return out
}

func (a *App) songStarredLocked(song subsonic.Song) bool {
	a.ensureFavoriteMapsLocked()
	if value, ok := a.favOverrides[song.ID]; ok {
		return value
	}
	return song.Starred != ""
}

func (a *App) IsStarred(song subsonic.Song) bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.songStarredLocked(song)
}

func (a *App) setSongStarredLocked(song subsonic.Song, starred bool) {
	a.ensureFavoriteMapsLocked()
	id := song.ID
	if id == "" {
		return
	}
	a.favOverrides = setBoolOverride(a.favOverrides, id, starred)
	mark := ""
	if starred {
		mark = "1"
	}
	if a.currentSong != nil && a.currentSong.ID == id {
		copied := *a.currentSong
		copied.Starred = mark
		a.currentSong = &copied
	}
	oldSongs := a.libraryStarred.Songs
	newSongs := make([]subsonic.Song, 0, len(oldSongs)+1)
	found := false
	for _, item := range oldSongs {
		if item.ID == id {
			if starred {
				copied := song
				copied.Starred = mark
				newSongs = append(newSongs, copied)
				found = true
			}
			continue
		}
		newSongs = append(newSongs, item)
	}
	if starred && !found {
		copied := song
		copied.Starred = mark
		newSongs = append(newSongs, copied)
	}
	starredCopy := a.libraryStarred
	starredCopy.Songs = newSongs
	a.libraryStarred = starredCopy
}

func (a *App) ToggleFavorite(song subsonic.Song) {
	a.mu.Lock()
	if a.client == nil || song.ID == "" {
		a.mu.Unlock()
		return
	}
	target := !a.songStarredLocked(song)
	client := a.client
	id := song.ID
	a.mu.Unlock()
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		var err error
		if target {
			err = client.Star(ctx, id, "song")
		} else {
			err = client.Unstar(ctx, id, "song")
		}
		a.mu.Lock()
		defer a.mu.Unlock()
		if err != nil {
			a.setNoteLocked("Could not update favorite: " + err.Error())
			return
		}
		a.setSongStarredLocked(song, target)
	}()
}

func (a *App) SetSongRating(song subsonic.Song, rating int) {
	a.mu.Lock()
	if a.client == nil || song.ID == "" {
		a.mu.Unlock()
		return
	}
	client := a.client
	a.mu.Unlock()
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		err := client.SetRating(ctx, song.ID, rating)
		a.mu.Lock()
		defer a.mu.Unlock()
		if err != nil {
			a.setNoteLocked("Could not update rating: " + err.Error())
			return
		}
		a.ratingOverrides = setIntOverride(a.ratingOverrides, song.ID, rating)
		if rating > 0 {
			a.setNoteLocked("Rated " + itoa(rating) + " stars")
		} else {
			a.setNoteLocked("Rating cleared")
		}
	}()
}

func itoa(n int) string {
	if n == 0 {
		return "0"
	}
	neg := n < 0
	if neg {
		n = -n
	}
	var buf [20]byte
	i := len(buf)
	for n > 0 {
		i--
		buf[i] = byte('0' + n%10)
		n /= 10
	}
	if neg {
		i--
		buf[i] = '-'
	}
	return string(buf[i:])
}

func (a *App) StartTrackRadio(song subsonic.Song) {
	a.mu.Lock()
	if a.client == nil || song.ID == "" {
		a.mu.Unlock()
		return
	}
	client := a.client
	a.mu.Unlock()
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		songs, err := client.GetSimilarSongs2(ctx, song.ID, 50)
		a.mu.Lock()
		defer a.mu.Unlock()
		if err != nil {
			a.setNoteLocked("Could not start radio: " + err.Error())
			return
		}
		if len(songs) == 0 {
			a.setNoteLocked("No similar songs found.")
			return
		}
		a.playListLocked(songs, 0, false)
	}()
}

func (a *App) enqueueDownloadsLocked(songs []subsonic.Song, group, source string) (int, error) {
	cfg := a.Cfg.View()
	if cfg.OfflineMode {
		return 0, errOfflineDownloads
	}
	if a.client == nil {
		return 0, errNotConnected
	}
	if a.downloads == nil {
		return 0, errDownloadsUnavailable
	}
	client := a.client
	headers := client.Headers()
	quality := normalizeDownloadQuality(cfg.DownloadQuality)
	bitRate := downloadQualityBitRate(quality)
	reqs := make([]downloads.EnqueueRequest, 0, len(songs))
	for _, song := range songs {
		if song.ID == "" || strings.TrimSpace(song.PreviewURL) != "" {
			continue
		}
		job := downloadJobForSong(song, group, source)
		var rawURL string
		var err error
		if quality == "lossless" {
			rawURL, err = client.DownloadURL(song.ID)
		} else {
			rawURL, err = client.StreamURL(song.ID, bitRate, "mp3")
			job.Suffix = "mp3"
		}
		if err != nil {
			continue
		}
		reqs = append(reqs, downloads.EnqueueRequest{
			Job:     job,
			URL:     rawURL,
			Headers: headers,
		})
	}
	if len(reqs) == 0 {
		return 0, errNoDownloadableSongs
	}
	ids := a.downloads.EnqueueBatch(reqs)
	return len(ids), nil
}

func (a *App) DownloadSong(song subsonic.Song) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.client == nil || song.ID == "" {
		return
	}
	if a.downloads == nil {
		a.setNoteLocked("Download failed: downloads are unavailable")
		return
	}
	if _, err := a.enqueueDownloadsLocked([]subsonic.Song{song}, "song", "song"); err != nil {
		a.setNoteLocked("Download failed: " + err.Error())
		return
	}
	a.setNoteLocked("Added to downloads: " + song.Title)
}

func (a *App) DownloadAlbum(album subsonic.AlbumWithSongs) {
	a.mu.Lock()
	if a.client == nil || album.ID == "" {
		a.mu.Unlock()
		return
	}
	if len(album.Songs) == 0 {
		client := a.client
		a.mu.Unlock()
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		detail, err := client.GetAlbum(ctx, album.ID)
		if err != nil {
			a.SetNote("Download failed: " + err.Error())
			return
		}
		a.mu.Lock()
		album = detail
		if len(album.Songs) == 0 {
			a.setNoteLocked("This album has no songs.")
			a.mu.Unlock()
			return
		}
	}
	n, err := a.enqueueDownloadsLocked(album.Songs, "album:"+album.ID, "album")
	if err != nil {
		msg := "Download failed: " + err.Error()
		a.setNoteLocked(msg)
		a.mu.Unlock()
		return
	}
	a.setNoteLocked("Queued " + itoa(n) + " songs for download")
	a.mu.Unlock()
}

// DownloadPlaylist queues every song in a playlist that is not downloaded yet.
func (a *App) DownloadPlaylist(playlist subsonic.PlaylistWithSongs) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.client == nil {
		return
	}
	if len(playlist.Entries) == 0 {
		a.setNoteLocked("This playlist has no songs.")
		return
	}
	n, err := a.enqueueDownloadsLocked(playlist.Entries, "playlist:"+playlist.ID, "playlist")
	if err != nil {
		a.setNoteLocked("Download failed: " + err.Error())
		return
	}
	a.setNoteLocked("Queued " + itoa(n) + " songs for download")
}

// GoToAlbum / GoToArtist helpers for context menu.
func (a *App) GoToAlbum(song subsonic.Song) {
	if song.AlbumID == "" {
		a.SetNote("Album information is unavailable.")
		return
	}
	a.OpenAlbum(subsonic.Album{
		ID:       song.AlbumID,
		Name:     song.Album,
		Artist:   song.Artist,
		ArtistID: song.ArtistID,
		CoverArt: song.CoverArt,
	})
}

func (a *App) GoToArtist(song subsonic.Song) {
	if song.ArtistID == "" {
		a.SetNote("Artist information is unavailable.")
		return
	}
	a.OpenArtist(subsonic.Artist{ID: song.ArtistID, Name: song.Artist})
}

func (a *App) ShowTrackPath(song subsonic.Song) {
	if song.Path != "" {
		a.SetNote(song.Path)
	} else {
		a.SetNote("File path is unavailable.")
	}
}

// GetTrackInfo publishes the song immediately for the info window and, when a
// server is available, refreshes it with getSong metadata in the background.
func (a *App) GetTrackInfo(song subsonic.Song) {
	a.mu.Lock()
	a.trackInfoSeq++
	seq := a.trackInfoSeq
	a.trackInfo = TrackInfoState{SongID: song.ID, Song: song}
	client := a.client
	offline := a.Cfg != nil && a.Cfg.View().OfflineMode
	if client == nil || song.ID == "" || offline {
		a.mu.Unlock()
		return
	}
	a.trackInfo.Loading = true
	a.mu.Unlock()

	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		detail, err := client.GetSong(ctx, song.ID)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.trackInfoSeq != seq || a.client != client {
			return
		}
		a.trackInfo.Loading = false
		if err != nil {
			a.trackInfo.Error = err.Error()
			return
		}
		a.trackInfo.Song = mergeTrackInfoSong(song, detail)
	}()
}

// mergeTrackInfoSong overlays the fields returned by getSong onto the song the
// caller already had, so a sparse server response never blanks out known data.
func mergeTrackInfoSong(base, detail subsonic.Song) subsonic.Song {
	out := base
	if detail.ID != "" {
		out.ID = detail.ID
	}
	setStr := func(dst *string, v string) {
		if v != "" {
			*dst = v
		}
	}
	setStr(&out.Title, detail.Title)
	setStr(&out.Album, detail.Album)
	setStr(&out.AlbumID, detail.AlbumID)
	setStr(&out.Artist, detail.Artist)
	setStr(&out.ArtistID, detail.ArtistID)
	setStr(&out.Genre, detail.Genre)
	setStr(&out.CoverArt, detail.CoverArt)
	setStr(&out.Suffix, detail.Suffix)
	setStr(&out.ContentType, detail.ContentType)
	setStr(&out.Path, detail.Path)
	setStr(&out.Starred, detail.Starred)
	setStr(&out.Created, detail.Created)
	if len(detail.Artists) > 0 {
		out.Artists = append([]subsonic.ArtistRef(nil), detail.Artists...)
	}
	if detail.Track > 0 {
		out.Track = detail.Track
	}
	if detail.DiscNumber > 0 {
		out.DiscNumber = detail.DiscNumber
	}
	if detail.Year > 0 {
		out.Year = detail.Year
	}
	if detail.Duration > 0 {
		out.Duration = detail.Duration
	}
	if detail.BitRate > 0 {
		out.BitRate = detail.BitRate
	}
	if detail.Size > 0 {
		out.Size = detail.Size
	}
	if detail.PlayCount > 0 {
		out.PlayCount = detail.PlayCount
	}
	if detail.UserRating > 0 {
		out.UserRating = detail.UserRating
	}
	if detail.ReplayGain != nil {
		rg := *detail.ReplayGain
		out.ReplayGain = &rg
	}
	return out
}

func repeatLabel(mode playback.RepeatMode) string {
	return RepeatModeName(mode)
}
