package appcore

import (
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/playback"
	"github.com/noanGit/aura-crossplatform/linux/internal/secrets"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

func (a *App) Logout() {
	a.mu.Lock()
	a.finalizeListenSessionLocked(false, a.nowTime())
	cfg := a.Cfg.View()
	ids := make([]string, 0, len(cfg.Servers)+1)
	seen := map[string]bool{}
	addID := func(id string) {
		id = strings.TrimSpace(id)
		if id == "" || id == secrets.GlobalKey || seen[id] {
			return
		}
		seen[id] = true
		ids = append(ids, id)
	}
	for _, srv := range cfg.Servers {
		addID(srv.ID)
	}
	addID(cfg.CurrentServer)
	addID(a.server.ID)

	if a.prefetchCancel != nil {
		a.prefetchCancel()
		a.prefetchCancel = nil
	}
	a.prefetchSeq.Add(1)
	if a.player != nil {
		a.player.Stop()
		a.player.SetVolume(0)
	}
	if a.crossPlayer != nil {
		a.crossPlayer.Stop()
		a.crossPlayer.SetVolume(0)
	}
	a.resetPitchLocked()
	a.fadeSeq++
	a.crossfadeActive = false
	a.crossfadePrevSong = nil
	a.crossfadeDur = 0
	a.currentSong = nil
	a.trackLoaded = false
	a.isPlaying = false
	a.outputVolume = 0
	a.positionMS = 0
	a.durationMS = 0
	a.fraction = 0
	a.streamBaseMS = 0
	a.seekTargetMS = 0
	a.seekStarted = time.Time{}
	a.seekGraceUntil = time.Time{}
	a.scrobbleSubmitted = false
	a.nowPlayingSubmitted = false
	a.queue = playback.NewQueue()
	a.refreshQueueLocked()

	a.lyricsSeq++
	a.lyrics = LyricsState{}
	a.lyricsActive = false
	a.lyricsDoc = LyricsDocument{}
	a.lyricsActiveIdx = 0
	a.trackInfoSeq++
	a.trackInfo = TrackInfoState{}

	a.playlists = nil
	a.playlistsLoaded = false
	a.playlistsLoading = false
	a.playlistsError = ""

	a.homeSeq++
	a.home = HomeState{}
	a.libraryAlbums = nil
	a.libraryArtists = nil
	a.librarySongs = nil
	a.libraryStarred = subsonic.Starred2{}
	a.albumsLoaded = false
	a.songsLoaded = false
	a.artistsLoaded = false
	a.favoritesLoaded = false
	a.prefetchStarted = false

	a.search = SearchState{}
	a.detailSeq++
	a.detail = DetailState{}
	a.lastDetailReq = detailRequest{}
	a.detailOrigin = ""
	a.history = nil
	a.historyIndex = -1
	a.suppressHistory = false

	a.favOverrides = map[string]bool{}
	a.ratingOverrides = map[string]int{}
	a.mixes = nil
	a.mixesReady = false
	a.radarSeq++
	a.radar = RadarState{}
	a.radarHidden = map[string]bool{}
	a.radarUnfollowed = nil
	a.radarTracks = map[string]radarTrackCache{}
	a.radarTrackLoading = map[string]bool{}
	a.radarTrackErrors = map[string]string{}

	a.genresSeq++
	a.genres = nil
	a.genresLoaded = false
	a.genresLoading = false
	a.musicFoldersSeq++
	a.musicFolders = nil
	a.musicFoldersLoaded = false
	a.musicFoldersLoading = false
	a.scan = LibraryScanState{}

	a.connected = false
	a.connecting = false
	a.connectNote = ""
	a.client = nil
	a.server = subsonic.Server{}
	a.Controller.client = nil
	a.Controller.server = subsonic.Server{}
	a.route = RouteState{Name: "home"}
	a.setNoteLocked("Logged out.")
	a.syncMPRISLocked()
	_ = a.Cfg.Update(func(c *config.Config) {
		c.Servers = nil
		c.CurrentServer = ""
		c.LastQueue = nil
		c.LastTrack = 0
	})
	a.mu.Unlock()

	for _, id := range ids {
		_ = a.Secrets.Delete(id)
	}
}
