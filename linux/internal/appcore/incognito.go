package appcore

// incognitoEnabled reports whether Incognito Mode is currently active.
// While it is on, Discord RPC is stopped, local listening history/stats are
// not written, server now-playing/scrobble requests are skipped, and no
// external listening integrations receive play data.
func (a *App) incognitoEnabled() bool {
	if a == nil || a.Cfg == nil {
		return false
	}
	return a.Cfg.View().IncognitoEnabled()
}

// resetTrackTrackingLocked prepares the per-track submission flags and starts
// a fresh listening session when a new track begins. In Incognito Mode both
// flags are pre-marked so leaving Incognito mid-track does not suddenly
// scrobble or count the already-running track.
func (a *App) resetTrackTrackingLocked() {
	suppressed := a.incognitoEnabled() || (a.currentSong != nil && a.currentSong.PreviewURL != "")
	a.scrobbleSubmitted = suppressed
	a.nowPlayingSubmitted = suppressed
	if a.currentSong != nil {
		a.beginListenSessionLocked(*a.currentSong, a.nowTime())
	} else {
		a.finalizeListenSessionLocked(false, a.nowTime())
	}
}

// suppressCurrentTrackTrackingLocked prevents the currently playing track
// from being scrobbled or counted in local history after Incognito Mode is
// switched on. The next track starts fresh via resetTrackTrackingLocked.
func (a *App) suppressCurrentTrackTrackingLocked() {
	a.scrobbleSubmitted = true
	a.nowPlayingSubmitted = true
	if a.listen != nil {
		a.suppressListenSessionLocked(a.listen)
	}
}
