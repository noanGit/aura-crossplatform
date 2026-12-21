package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"io"
	"os"
	"runtime/debug"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/app"
	"gioui.org/f32"
	"gioui.org/io/clipboard"
	"gioui.org/io/event"
	"gioui.org/io/key"
	"gioui.org/io/pointer"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/text"
	"gioui.org/unit"
	"gioui.org/widget"
)

type coverCacheState struct {
	path      string
	loaded    bool
	checkedAt time.Time
}

type lyricSyncState struct {
	active    int
	sig       string
	width     int
	browsing  bool
	prev      int
	animStart time.Time
}

type UI struct {
	core      *appcore.App
	window    *app.Window
	platform  platformWindow
	ops       op.Ops
	shaper    *text.Shaper
	images    *imageStore
	imageMu   sync.Mutex
	aurora    *auroraState
	lastFrame time.Time

	clicks  map[string]*clickArea
	frameID uint64
	frameDT time.Duration

	windowMetric     unit.Metric
	haveWindowMetric bool
	editors          map[string]*editorState
	sliders          map[string]*sliderState
	scrolls          map[string]*scrollState
	lists            map[string]*layout.List

	homeShelfPages map[string]int
	pageWindows    map[string]*pageCoverWindow
	coverReady     atomic.Bool
	coverRefresh   bool
	greeting       greetingAnimState
	splash         splashState

	coverCacheMu sync.Mutex
	coverCache   *lruCache[string, *coverCacheState]
	tintCache    *lruCache[string, color.NRGBA]
	tintPending  map[string]bool

	// per-frame scheduling / text measurement caches
	needsAnimation bool
	invalidateOnce bool
	textMetrics    *lruCache[textMeasureKey, image.Point]
	measureOps     op.Ops

	gridCache gridCacheState

	logLayoutValid bool
	logLayoutKey   logLayoutKey
	logLayout      lyricLayout

	// root pointer tracker (global window coordinates)
	rootPointer struct {
		pos  f32.Point
		init bool
	}

	// startup / welcome
	started        bool
	welcomePrefill bool

	// navigation / layout
	sidebarOpen        bool
	sidebarInitialized bool
	narrow             bool
	windowMinimized    bool
	lastWidth          int
	lastHeight         int
	lastRouteKey       string
	routeFadeStart     time.Time
	sectionRoute       string
	scrollRequests     map[string]float32

	// pages
	pageSongs      int
	pageAlbums     int
	pageArtists    int
	pageFavorites  int
	selectedMixID  string
	radarReleaseID string

	// search
	searchQuery      string
	suggestHidden    bool
	lastSuggestQuery string
	lastSuggestLib   string
	suggestions      []appcore.Suggestion
	suggestionsRect  image.Rectangle

	// panes / player
	queueOpen       bool
	lyricsOpen      bool
	nowPlayingOpen  bool
	tunerOpen       bool
	playerBarRect   image.Rectangle
	tunerButtonRect image.Rectangle
	npAlpha         float32

	// layout/scroll culling state
	renderViewportActive bool
	renderViewportOff    int
	renderViewportH      int
	layoutOriginY        int

	// lyrics view cache
	lyricMetrics    map[string]lyricLayout
	lyricSync       map[string]lyricSyncState
	lyricManual     map[string]time.Time
	lyricPrevActive int
	lyricAnimStart  time.Time

	// settings
	serverEditID   string
	serverFormNote string
	noteAtSave     string

	settingsPane                   string
	settingsInit                   map[string]bool
	settingsFoldersRequested       bool
	settingsGenresRequested        bool
	settingsLastfmEditing          bool
	settingsLastfmPending          bool
	settingsDeleteDownloadsConfirm bool
	settingsClearCacheConfirm      bool
	settingsCacheCleared           bool
	settingsLogoutConfirm          bool
	settingsGenrePickerOpen        bool
	settingsVersionCopied          bool
	settingsLogsCopied             bool
	settingsClipboardText          string

	// menus
	serverMenuOpen   bool
	trackMenuOpen    bool
	trackMenuSong    subsonic.Song
	trackMenuPos     image.Point
	albumMenuOpen    bool
	albumMenuAlbum   subsonic.Album
	albumMenuPos     image.Point
	artistMenuOpen   bool
	artistMenuArtist subsonic.Artist
	artistMenuPos    image.Point
	sidebarRect      image.Rectangle
	searchRect       image.Rectangle
	serverPillRect   image.Rectangle
	mainPageRect     image.Rectangle

	// track info modal
	trackInfoOpen bool
	trackInfoSong subsonic.Song

	// share modal / clipboard
	shareOpen           bool
	shareKind           string
	shareSong           subsonic.Song
	shareAlbum          subsonic.Album
	shareArtist         subsonic.Artist
	shareCopiedPlatform string
	lastClipboardSeq    uint64

	// playlist modals
	playlistCreateOpen bool
	playlistCreateSong string
	playlistRenameOpen bool
	playlistDeleteOpen bool
	playlistAddOpen    bool
	playlistAddSong    subsonic.Song
	playlistModalID    string
	playlistModalName  string

	// download confirmations
	downloadsConfirmDeleteAll bool
	downloadsConfirmDeadline  time.Time

	update updateUIState

	// equalizer band faders
	eqFaderStates [config.EqualizerBandCount]eqFaderState

	// --debug performance overlay
	debugEnabled   bool
	debugSampler   *debugSampler
	debugFPS       float64
	debugFPSAccum  time.Duration
	debugFPSCount  int
	debugLastFrame time.Time
}

func Run() (code int) {
	setProcessName("aura")
	defer func() {
		if r := recover(); r != nil {
			reportFatal(fmt.Errorf("unexpected panic: %v", r), debug.Stack())
			code = 1
		}
	}()
	appcore.PanicReporter = reportFatal
	debugMode := debugFlagEnabled(os.Args[1:])
	paths := config.DefaultPaths()
	core, err := appcore.New(paths)
	if err != nil {
		reportFatal(fmt.Errorf("failed to start: %w", err), nil)
		return 1
	}
	i18n.Init(core.Snapshot().Cfg.Language)
	ui := newUI(core)
	ui.debugEnabled = debugMode
	if debugMode {
		ui.debugSampler = newDebugSampler()
		defer ui.debugSampler.Close()
	}
	app.ID = "dev.noan.Aura.Crossplatform"
	app.Icon = loadWindowIcons()
	initialWindow, restoreMode := restoredWindowState(core.Snapshot().Cfg)
	ui.window = new(app.Window)
	ui.window.Option(
		app.Title(appDisplayName),
		app.Size(unit.Dp(float32(initialWindow.width)), unit.Dp(float32(initialWindow.height))),
		app.MinSize(800, 600),
		app.Decorated(true),
	)
	// Start windowed at the last normal size, then restore maximized/fullscreen
	// once the window exists. This keeps the saved normal size as the restore
	// geometry when the user later leaves maximized/fullscreen mode.
	restoreModePending := restoreMode != app.Windowed
	saver := newWindowStateSaver(core, initialWindow)
	for {
		e := ui.window.Event()
		if restoreModePending {
			restoreModePending = false
			if _, destroyed := e.(app.DestroyEvent); !destroyed {
				ui.window.Option(restoreMode.Option())
			}
		}
		ui.handlePlatformEvent(e)
		switch e := e.(type) {
		case app.ConfigEvent:
			ui.observeWindowConfig(e.Config, saver)
			ui.windowMinimized = e.Config.Mode == app.Minimized
			ui.window.Invalidate()
		case app.DestroyEvent:
			saver.flushNow()
			core.Close()
			if e.Err != nil {
				reportFatal(fmt.Errorf("window closed with error: %w", e.Err), nil)
				return 1
			}
			return 0
		case app.FrameEvent:
			gtx := app.NewContext(&ui.ops, e)
			if err := ui.safeFrame(func() error {
				ui.Frame(gtx)
				return nil
			}); err != nil {
				saver.flushNow()
				core.Close()
				if fp, ok := err.(*framePanic); ok {
					reportFatal(fp.err, fp.stack)
				} else {
					reportFatal(err, nil)
				}
				return 1
			}
			e.Frame(gtx.Ops)
			if ui.update.quitRequested {
				saver.flushNow()
				core.Close()
				return 0
			}
		}
	}
}

func newUI(core *appcore.App) *UI {
	u := &UI{
		core:           core,
		shaper:         text.NewShaper(text.WithCollection(loadFonts()), text.NoSystemFonts()),
		images:         newImageStore(),
		clicks:         map[string]*clickArea{},
		editors:        map[string]*editorState{},
		sliders:        map[string]*sliderState{},
		scrolls:        map[string]*scrollState{},
		lists:          map[string]*layout.List{},
		homeShelfPages: map[string]int{},
		pageWindows:    map[string]*pageCoverWindow{},
		coverCache:     newLRU[string, *coverCacheState](512),
		tintCache:      newLRU[string, color.NRGBA](256),
		tintPending:    map[string]bool{},
		textMetrics:    newLRU[textMeasureKey, image.Point](2048),
		scrollRequests: map[string]float32{},
		lyricMetrics:   map[string]lyricLayout{},
		lyricSync:      map[string]lyricSyncState{},
		lyricManual:    map[string]time.Time{},
		sidebarOpen:    true,
		sectionRoute:   "home",
		lastFrame:      time.Now(),
		settingsPane:   "servers",
		settingsInit:   map[string]bool{},
		update:         newUpdateUIState(),
	}
	u.images.async = true
	u.images.onReady = u.requestRedraw
	if core != nil {
		core.SetCoverReadyCallback(func() {
			u.coverReady.Store(true)
			u.requestRedraw()
		})
	}
	return u
}

func (u *UI) requestRedraw() {
	if u.window != nil {
		u.window.Invalidate()
	}
}

func (u *UI) startup(snap appcore.Snapshot) {
	if u.started {
		return
	}
	u.started = true
	if !snap.Connected && snap.Server.URL != "" && !snap.Connecting {
		u.fillWelcome(snap.Server)
		u.welcomePrefill = true
		u.core.AutoConnect()
		u.splash.waitingForServer = true
		u.splash.sawConnecting = false
	} else if snap.Connecting {
		u.splash.waitingForServer = true
		u.splash.sawConnecting = true
	}
}

func (u *UI) fillWelcome(srv subsonic.Server) {
	u.setEditorText("welcome:url", srv.URL)
	u.setEditorText("welcome:user", srv.Username)
	u.setEditorText("welcome:pass", srv.Password)
}

func (u *UI) Frame(gtx layout.Context) {
	u.windowMetric = gtx.Metric
	u.haveWindowMetric = true
	u.frameID++
	defer u.clearStaleClickStates()
	u.needsAnimation = false
	u.invalidateOnce = false
	u.coverRefresh = u.coverReady.Swap(false)
	if u.debugEnabled {
		u.updateDebugFPS(gtx.Now)
	}
	snap := u.core.Snapshot()
	u.syncTitleBar(snap)
	u.syncMadeSelection(snap)
	u.syncRadarSelection(snap)
	th := makeTheme(snap)
	switch snap.Route.Name {
	case "home", "made", "radar", "wrapped", "songs", "playlists", "albums", "artists", "favorites", "downloads":
		u.sectionRoute = snap.Route.Name
	}
	u.startup(snap)
	u.maybeStartUpdateCheck()
	u.pollUpdateEvents()
	u.core.SetLyricsActive(u.lyricsOpen || u.nowPlayingOpen)

	dt := gtx.Now.Sub(u.lastFrame)
	if dt <= 0 || dt > 200*time.Millisecond {
		dt = time.Second / 60
	}
	u.lastFrame = gtx.Now
	u.frameDT = dt
	u.advanceHover()

	w := gtx.Constraints.Max.X
	h := gtx.Constraints.Max.Y
	u.lastWidth = w
	u.lastHeight = h

	splashNow := gtx.Now
	if splashNow.IsZero() {
		splashNow = time.Now()
	}
	u.updateSplash(splashNow, snap)
	splashAlpha := u.splashOpacity(splashNow)
	if u.splashOpaque() || (splashAlpha >= 0.999 && !u.splash.done) {
		u.drawSplashOverlay(gtx, splashNow, w, h, snap, false)
		if u.debugEnabled {
			u.drawDebugOverlay(gtx, w, h)
		}
		if !u.windowMinimized {
			gtx.Execute(op.InvalidateCmd{At: gtx.Now.Add(time.Second / 60)})
		}
		return
	}

	// read global pointer position (pass-through)
	u.readRootPointer(gtx)
	u.handleGlobalKeys(gtx)
	if snap.ClipboardSeq != 0 && snap.ClipboardSeq != u.lastClipboardSeq {
		u.lastClipboardSeq = snap.ClipboardSeq
		if txt := snap.ClipboardText; txt != "" {
			gtx.Execute(clipboard.WriteCmd{Type: "text/plain", Data: io.NopCloser(strings.NewReader(txt))})
		}
	}

	// responsive breakpoint
	narrow := w < gtx.Dp(unit.Dp(1000))
	if !u.sidebarInitialized {
		u.sidebarInitialized = true
		u.narrow = narrow
		u.sidebarOpen = !narrow
	} else if narrow != u.narrow {
		u.narrow = narrow
		u.sidebarOpen = !narrow
	}

	// route page fade
	rkey := snap.Route.Name + "|" + snap.Route.DetailKind + "|" + snap.Detail.ID
	if rkey != u.lastRouteKey {
		u.lastRouteKey = rkey
		u.routeFadeStart = gtx.Now
	}
	// Now Playing slides up from the bottom while fading in, matching the
	// official Mac overlay's 0.28 s ease-in-out transition.
	target := float32(0)
	if u.nowPlayingOpen {
		target = 1
	}
	if u.npAlpha < target {
		u.npAlpha = clampF(u.npAlpha+float32(dt.Seconds())/0.28, 0, 1)
	} else if u.npAlpha > target {
		u.npAlpha = clampF(u.npAlpha-float32(dt.Seconds())/0.28, 0, 1)
	}
	if u.npAlpha != target {
		u.needsAnimation = true
	}

	// Now Playing replaces the library/sidebar area above the player bar, like
	// the Mac overlay; the player bar stays visible and interactive below it.
	npH := h - u.playerBarHeight(gtx, h)
	if npH < 1 {
		npH = h
	}
	if !snap.Connected {
		u.drawBackground(gtx, snap, false)
		u.drawWelcome(gtx, snap)
	} else {
		// Keep the root background behind the translucent player bar identical in
		// both normal and full-screen states, so the bar never flashes at the end
		// of the Now Playing transition.
		u.drawBackground(gtx, snap, false)
		if u.npAlpha > 0.999 {
			u.drawNowPlaying(gtx, snap, th, w, npH)
		} else {
			u.drawShell(gtx, snap, w, h)
			// search suggestions are drawn above shell/sidebar but below Now Playing
			if len(u.suggestions) > 0 && !u.suggestHidden {
				u.drawSuggestionsOverlay(gtx, snap, w, h)
			}
			if u.npAlpha > 0.001 {
				u.drawNowPlaying(gtx, snap, th, w, npH)
			}
		}
		// The player bar is always drawn last, in the same order and over the
		// same background, during and after the full-screen animation.
		barH := u.playerBarHeight(gtx, h)
		u.playerBarRect = image.Rect(0, npH, w, h)
		withRect(gtx, image.Rect(0, npH, w, h), func(g layout.Context) layout.Dimensions {
			u.drawPlayerBar(g, snap, th, w, barH)
			return layout.Dimensions{Size: image.Pt(w, barH)}
		})
	}
	// Menus and modals sit above Now Playing so they can be opened from it.
	if snap.Connected {
		if u.tunerOpen {
			u.drawTunerOverlay(gtx, snap, th, w, h)
		}
		if u.trackMenuOpen {
			u.drawTrackMenuOverlay(gtx, snap, w, h)
		}
		if u.albumMenuOpen {
			u.drawAlbumMenuOverlay(gtx, snap, w, h)
		}
		if u.artistMenuOpen {
			u.drawArtistMenuOverlay(gtx, snap, w, h)
		}
		if u.serverMenuOpen {
			u.drawServerMenuOverlay(gtx, snap, w, h)
		}
		u.drawModals(gtx, snap, th, w, h)
	}
	if u.update.modalOpen {
		u.drawUpdateModal(gtx, th, w, h)
	}
	if !u.splash.done {
		u.drawSplashOverlay(gtx, splashNow, w, h, snap, true)
	}
	if u.debugEnabled {
		u.drawDebugOverlay(gtx, w, h)
	}

	// register global pointer tracker last so it sees all events, but passes them through
	u.registerRootPointer(gtx, w, h)

	u.prunePageCoverWindows()
	u.scheduleNextFrame(gtx, snap)
}

// scheduleNextFrame replaces the old unconditional 60 fps redraw loop. The
// animated aurora stays at 60 fps whenever a visible window is showing it;
// otherwise frames are driven by input, active animations, playback and
// background loading state.
func (u *UI) scheduleNextFrame(gtx layout.Context, snap appcore.Snapshot) {
	const frame60 = time.Second / 60
	if u.invalidateOnce {
		u.invalidateOnce = false
		gtx.Execute(op.InvalidateCmd{})
		return
	}
	if u.needsAnimation {
		gtx.Execute(op.InvalidateCmd{At: gtx.Now.Add(frame60)})
		return
	}
	if !u.windowMinimized && !lightThemeActive {
		// The aurora background is a continuous 60 fps animation whenever the
		// window is on screen.
		gtx.Execute(op.InvalidateCmd{At: gtx.Now.Add(frame60)})
		return
	}
	delay := u.pollDelay(snap)
	if !u.downloadsConfirmDeadline.IsZero() {
		d := u.downloadsConfirmDeadline.Sub(gtx.Now)
		if d < 0 {
			d = 0
		}
		if delay == 0 || d < delay {
			delay = d
		}
	}
	if u.debugEnabled && !u.windowMinimized {
		const overlayRefresh = 250 * time.Millisecond
		if delay == 0 || delay > overlayRefresh {
			delay = overlayRefresh
		}
	}
	if delay > 0 {
		if delay < frame60 {
			delay = frame60
		}
		gtx.Execute(op.InvalidateCmd{At: gtx.Now.Add(delay)})
	}
}

func (u *UI) pollDelay(snap appcore.Snapshot) time.Duration {
	if snap.CurrentSong != nil && (snap.Playing || snap.CrossfadeActive) {
		return 50 * time.Millisecond
	}
	if snap.Connecting || snap.Home.Loading || snap.Search.Loading || snap.PlaylistsLoading ||
		snap.Detail.Loading || snap.Lyrics.Loading || snap.TrackInfo.Loading || snap.Share.Loading ||
		snap.Radar.Loading || len(snap.Radar.TrackLoading) > 0 ||
		snap.DownloadStats.Active > 0 || snap.DownloadStats.Waiting > 0 ||
		snap.Scan.Scanning || snap.LastfmConnecting || snap.GeminiChecking || snap.LyricsServerTesting ||
		u.update.downloading {
		return 100 * time.Millisecond
	}
	if snap.PrefetchStarted && (!snap.AlbumsLoaded || !snap.SongsLoaded || !snap.ArtistsLoaded || !snap.FavoritesLoaded) {
		return 150 * time.Millisecond
	}
	return 0
}

func (u *UI) anyEditorFocused(gtx layout.Context) bool {
	for _, st := range u.editors {
		if st != nil && gtx.Focused(&st.ed) {
			return true
		}
	}
	return false
}

func (u *UI) handleGlobalKeys(gtx layout.Context) {
	// Shortcuts from the official Mac app, adapted to PC conventions:
	// Command becomes Ctrl, and playback/navigation keys are not intercepted
	// while a text field is focused so typing (Space, arrows, Ctrl+Left/Right)
	// keeps working.
	typing := u.anyEditorFocused(gtx)
	always := []event.Filter{
		key.Filter{Name: "F", Required: key.ModShortcut},
		key.Filter{Name: ",", Required: key.ModShortcut},
		key.Filter{Name: key.NameEscape},
	}
	filters := make([]event.Filter, 0, len(always)+16)
	filters = append(filters, always...)
	if !typing {
		filters = append(filters,
			key.Filter{Name: key.NameSpace},
			key.Filter{Name: key.NameRightArrow, Required: key.ModShortcut},
			key.Filter{Name: key.NameLeftArrow, Required: key.ModShortcut},
			key.Filter{Name: "S", Required: key.ModShortcut | key.ModShift},
			key.Filter{Name: "R", Required: key.ModShortcut},
			key.Filter{Name: key.NameUpArrow, Required: key.ModShortcut},
			key.Filter{Name: key.NameDownArrow, Required: key.ModShortcut},
			key.Filter{Name: "L", Required: key.ModShortcut | key.ModShift},
			key.Filter{Name: "A", Required: key.ModShortcut | key.ModShift},
			key.Filter{Name: "R", Required: key.ModShortcut | key.ModShift},
			key.Filter{Name: "L", Required: key.ModShortcut},
			key.Filter{Name: "1", Required: key.ModShortcut},
			key.Filter{Name: "2", Required: key.ModShortcut},
			key.Filter{Name: "3", Required: key.ModShortcut},
			key.Filter{Name: "B", Required: key.ModShortcut},
			key.Filter{Name: key.NameUpArrow, Required: key.ModShortcut | key.ModAlt},
			key.Filter{Name: key.NameDownArrow, Required: key.ModShortcut | key.ModAlt},
			key.Filter{Name: "0", Required: key.ModShortcut | key.ModAlt},
		)
	}
	for {
		ev, ok := gtx.Event(filters...)
		if !ok {
			break
		}
		ke, ok := ev.(key.Event)
		if !ok || ke.State != key.Press {
			continue
		}
		u.invalidateOnce = true
		snap := u.core.Snapshot()
		switch {
		case ke.Name == "F" && ke.Modifiers == key.ModShortcut:
			u.requestFocus("search")
			u.suggestHidden = false
		case ke.Name == "," && ke.Modifiers == key.ModShortcut:
			u.nowPlayingOpen = false
			u.trackMenuOpen = false
			u.albumMenuOpen = false
			u.artistMenuOpen = false
			u.serverMenuOpen = false
			u.tunerOpen = false
			u.core.OpenSettings()
		case ke.Name == key.NameEscape:
			if u.closeTopModal() {
				// handled by the modal layer
			} else if u.trackMenuOpen {
				u.trackMenuOpen = false
			} else if u.albumMenuOpen {
				u.albumMenuOpen = false
			} else if u.artistMenuOpen {
				u.artistMenuOpen = false
			} else if u.serverMenuOpen {
				u.serverMenuOpen = false
			} else if u.tunerOpen {
				u.tunerOpen = false
			} else if u.nowPlayingOpen {
				u.nowPlayingOpen = false
			} else if len(u.suggestions) > 0 {
				u.suggestHidden = true
				u.suggestions = nil
			} else if snap.Route.Name == "made" && u.madeDetailVisible(snap) {
				u.selectedMixID = ""
			}
		case typing:
			// Only the always-on shortcuts above are active while editing text.
		case ke.Name == key.NameSpace:
			if snap.CurrentSong != nil {
				u.core.TogglePlay()
			}
		case ke.Name == key.NameRightArrow:
			u.core.NextTrack()
		case ke.Name == key.NameLeftArrow:
			u.core.PrevTrack()
		case ke.Name == "S":
			u.core.ToggleShuffle()
		case ke.Name == "R" && ke.Modifiers&key.ModShift == 0:
			u.core.CycleRepeat()
		case ke.Name == key.NameUpArrow && ke.Modifiers&key.ModAlt != 0:
			if snap.CurrentSong != nil {
				u.core.StepPitch(1)
			}
		case ke.Name == key.NameDownArrow && ke.Modifiers&key.ModAlt != 0:
			if snap.CurrentSong != nil {
				u.core.StepPitch(-1)
			}
		case ke.Name == "0" && ke.Modifiers == key.ModShortcut|key.ModAlt:
			if snap.CurrentSong != nil {
				u.core.ResetPitch()
			}
		case ke.Name == key.NameUpArrow:
			pct := clamp01(appcore.VolumePercentFromGain(snap.UserVolume) + 0.1)
			u.core.SetUserVolume(appcore.VolumeGainFromPercent(pct))
		case ke.Name == key.NameDownArrow:
			pct := clamp01(appcore.VolumePercentFromGain(snap.UserVolume) - 0.1)
			u.core.SetUserVolume(appcore.VolumeGainFromPercent(pct))
		case ke.Name == "L" && ke.Modifiers&key.ModShift != 0:
			if snap.CurrentSong != nil {
				u.nowPlayingOpen = !u.nowPlayingOpen
			}
		case ke.Name == "A" && ke.Modifiers&key.ModShift != 0:
			if snap.CurrentSong != nil && snap.CurrentSong.AlbumID != "" {
				u.nowPlayingOpen = false
				u.core.GoToAlbum(*snap.CurrentSong)
			}
		case ke.Name == "R" && ke.Modifiers&key.ModShift != 0:
			if snap.CurrentSong != nil && snap.CurrentSong.ArtistID != "" {
				u.nowPlayingOpen = false
				u.core.GoToArtist(*snap.CurrentSong)
			}
		case ke.Name == "L" && ke.Modifiers&key.ModShift == 0:
			if snap.CurrentSong != nil {
				u.core.ToggleFavorite(*snap.CurrentSong)
			}
		case ke.Name == "1":
			u.core.SetCoverSize("small")
		case ke.Name == "2":
			u.core.SetCoverSize("medium")
		case ke.Name == "3":
			u.core.SetCoverSize("large")
		case ke.Name == "B":
			u.sidebarOpen = !u.sidebarOpen
		}
	}
}

func (u *UI) readRootPointer(gtx layout.Context) {
	for {
		ev, ok := gtx.Event(pointer.Filter{
			Target: &u.rootPointer,
			Kinds:  pointer.Move | pointer.Press | pointer.Drag | pointer.Enter,
		})
		if !ok {
			break
		}
		pe, ok := ev.(pointer.Event)
		if !ok {
			continue
		}
		u.rootPointer.pos = pe.Position
		u.rootPointer.init = true
		if pe.Kind == pointer.Press && pe.Buttons == pointer.ButtonPrimary {
			u.invalidateOnce = true
			pt := image.Pt(int(pe.Position.X), int(pe.Position.Y))
			// A click outside a page-number field clears its focus. If the click
			// lands inside a pager field, widget.Editor requests focus again
			// while processing the same press.
			for k, st := range u.editors {
				if st != nil && strings.HasSuffix(k, ":entry") && gtx.Focused(&st.ed) {
					gtx.Execute(key.FocusCmd{})
				}
			}
			if !pt.In(u.searchRect) {
				// Clicking anywhere outside the search capsule leaves search
				// inactive: clear its keyboard focus and pending focus request.
				if st := u.editors["search"]; st != nil {
					st.focusRequest = false
					if gtx.Focused(&st.ed) {
						gtx.Execute(key.FocusCmd{})
					}
				}
				if len(u.suggestions) > 0 && !u.suggestHidden && !pt.In(u.suggestionsRect) {
					u.suggestHidden = true
				}
			}
		}
	}
}

func (u *UI) registerRootPointer(gtx layout.Context, w, h int) {
	area := clip.Rect(image.Rect(0, 0, w, h)).Push(gtx.Ops)
	pass := pointer.PassOp{}.Push(gtx.Ops)
	event.Op(gtx.Ops, &u.rootPointer)
	pass.Pop()
	area.Pop()
}

// --- Shell ---

func (u *UI) playerBarHeight(gtx layout.Context, h int) int {
	barH := gtx.Dp(unit.Dp(108))
	if h < 620 {
		barH = gtx.Dp(unit.Dp(94))
	}
	if barH > h/4 {
		barH = h / 4
	}
	return barH
}

func (u *UI) drawShell(gtx layout.Context, snap appcore.Snapshot, w, h int) {
	th := makeTheme(snap)
	barH := u.playerBarHeight(gtx, h)
	contentH := h - barH
	sw := gtx.Dp(unit.Dp(258))
	if sw > w-260 {
		sw = w / 2
	}
	wide := !u.narrow
	sidebarInline := wide && u.sidebarOpen
	sidebarOverlay := !wide && u.sidebarOpen

	mainX := 0
	mainW := w
	if sidebarInline {
		mainX = sw
		mainW = w - sw
	}
	pw := gtx.Dp(unit.Dp(388))
	paneVisible := (u.queueOpen || u.lyricsOpen) && w >= gtx.Dp(unit.Dp(760))
	if paneVisible {
		if mainW-pw < gtx.Dp(unit.Dp(280)) {
			paneVisible = false
			pw = 0
		} else {
			mainW -= pw
		}
	}
	topbar := u.narrow || !u.sidebarOpen
	topH := 0
	if topbar {
		topH = gtx.Dp(unit.Dp(44))
	}
	pageRect := image.Rect(mainX, topH, mainX+mainW, contentH)
	u.mainPageRect = pageRect

	// top bar
	if topbar {
		u.drawTopBar(gtx, snap, th, image.Rect(mainX, 0, mainX+mainW, topH))
	}

	// page
	if pageRect.Dx() > 10 && pageRect.Dy() > 10 {
		withRect(gtx, pageRect, func(gtx layout.Context) layout.Dimensions {
			fade := clampF(float32(gtx.Now.Sub(u.routeFadeStart).Seconds()/0.22), 0, 1)
			if fade < 0.99 {
				u.needsAnimation = true
			}
			var stack paint.OpacityStack
			if fade < 0.99 {
				stack = paint.PushOpacity(gtx.Ops, fade)
			}
			u.drawPage(gtx, snap, th, pageRect.Dx(), pageRect.Dy())
			if fade < 0.99 {
				stack.Pop()
			}
			return layout.Dimensions{Size: pageRect.Size()}
		})
	}

	// Floating circular back button on pushed detail pages, as on the Mac.
	if snap.Route.Name == "detail" {
		bs := gtx.Dp(unit.Dp(34))
		bx := pageRect.Min.X + gtx.Dp(unit.Dp(20))
		by := pageRect.Min.Y + gtx.Dp(unit.Dp(18))
		br := image.Rect(bx, by, bx+bs, by+bs)
		withRect(gtx, br, func(g layout.Context) layout.Dimensions {
			_, c := u.clickable(g, "detail:back-pinned", func(ig layout.Context) layout.Dimensions {
				u.drawIconTintCentered(ig, image.Rect(0, 0, bs, bs), "chevron-left", 15, colText)
				return layout.Dimensions{Size: image.Pt(bs, bs)}
			}, func(ig layout.Context, sz image.Point, c *clickArea) {
				alpha := lerpByte(0x3A, 0x55, c.hoverT())
				fillRRect(ig, image.Rectangle{Max: sz}, bs/2, color.NRGBA{R: 0x2C, G: 0x2C, B: 0x2F, A: alpha})
				strokeRRect(ig, image.Rect(0, 0, sz.X-1, sz.Y-1), bs/2, 1, whiteA(0x1A))
			})
			if c.clicked {
				u.core.BackFromDetail()
			}
			return layout.Dimensions{Size: image.Pt(bs, bs)}
		})
	}

	// right pane
	if paneVisible {
		paneRect := image.Rect(w-pw, 0, w, contentH)
		withRect(gtx, paneRect, func(gtx layout.Context) layout.Dimensions {
			u.drawRightPane(gtx, snap, th, paneRect.Dx(), paneRect.Dy())
			return layout.Dimensions{Size: paneRect.Size()}
		})
	}

	// sidebar (inline wide, or as an overlay drawer on narrow windows)
	if sidebarInline || sidebarOverlay {
		sbRect := image.Rect(0, 0, sw, contentH)
		u.sidebarRect = sbRect
		if sidebarOverlay {
			u.drawScrim(gtx, w, contentH, 0.5)
		}
		withRect(gtx, sbRect, func(gtx layout.Context) layout.Dimensions {
			u.drawSidebar(gtx, snap, th, sbRect.Dx(), sbRect.Dy(), sidebarOverlay)
			return layout.Dimensions{Size: sbRect.Size()}
		})
	} else {
		u.sidebarRect = image.Rectangle{}
	}
	if sidebarOverlay {
		// click outside drawer closes it
		if u.rootPointer.init {
			// dismiss via topbar menu button or clicking page: handled by topbar menu button at left
		}
	}

}

func (u *UI) drawScrim(gtx layout.Context, w, h int, alpha float32) {
	fillRect(gtx, image.Rect(0, 0, w, h), color.NRGBA{A: uint8(clampF(alpha, 0, 1) * 255)})
}

func (u *UI) drawTopBar(gtx layout.Context, snap appcore.Snapshot, th uiTheme, r image.Rectangle) {
	prevLight := lightThemeActive
	applyThemePalette(false)
	defer applyThemePalette(prevLight)
	withRect(gtx, r, func(gtx layout.Context) layout.Dimensions {
		W, H := r.Dx(), r.Dy()
		gradientRRect(gtx, image.Rect(0, 0, W, H), 0, color.NRGBA{R: 0x18, G: 0x17, B: 0x1D, A: 0xCC}, color.NRGBA{R: 0x12, G: 0x11, B: 0x17, A: 0xCC})
		fillRect(gtx, image.Rect(0, H-1, W, H), whiteA(0x12))
		btnG := exact(gtx, 34, 34)
		btnG.Constraints.Min = image.Point{}
		btnG.Constraints.Max = image.Pt(34, 34)
		tr := op.Offset(image.Pt(8, (H-34)/2)).Push(gtx.Ops)
		u.button(btnG, "topbar:menu", buttonSpec{Icon: "menu", IconSize: 18, W: 34, H: 34, Flat: true}, th, func() {
			u.sidebarOpen = !u.sidebarOpen
		})
		tr.Pop()
		title := snap.Route.Title
		if title == "" {
			title = appDisplayName
		}
		u.drawTextRow(gtx, image.Rect(50, 0, W-220, H), i18n.T(title), textOptions{size: 14, color: colText, bold: true})
		note := i18n.T(snap.Note)
		if note != "" {
			u.drawTextRow(gtx, image.Rect(W-260, 0, W-16, H), note, textOptions{size: 12, color: colMuted, align: text.End})
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	})
}

// --- Welcome ---

func (u *UI) drawWelcome(gtx layout.Context, snap appcore.Snapshot) {
	th := makeTheme(snap)
	W := gtx.Constraints.Max.X
	H := gtx.Constraints.Max.Y

	// Left brand panel: accent wash from the top-left over a dark translucent slab.
	panelW := gtx.Dp(unit.Dp(400))
	if panelW > W*42/100 {
		panelW = W * 42 / 100
	}
	if panelW < gtx.Dp(unit.Dp(260)) {
		panelW = gtx.Dp(unit.Dp(260))
	}
	func() {
		defer clip.Rect(image.Rect(0, 0, panelW, H)).Push(gtx.Ops).Pop()
		fillRect(gtx, image.Rect(0, 0, panelW, H), color.NRGBA{R: 0, G: 0, B: 0, A: 0x50})
		base := th.accent
		g1 := accentOpacity(base, 0.34)
		g2 := base
		g2.A = 0
		grad := paint.LinearGradientOp{
			Stop1:  f32.Pt(0, 0),
			Color1: g1,
			Stop2:  f32.Pt(float32(panelW), float32(H)),
			Color2: g2,
		}
		grad.Add(gtx.Ops)
		paint.PaintOp{}.Add(gtx.Ops)
		// radial-ish glow near the top-left corner
		pad := gtx.Dp(unit.Dp(340))
		g3 := accentOpacity(base, 0.18)
		rad := paint.LinearGradientOp{
			Stop1:  f32.Pt(0, 0),
			Color1: g3,
			Stop2:  f32.Pt(float32(pad), float32(pad)),
			Color2: color.NRGBA{A: 0},
		}
		rad.Add(gtx.Ops)
		paint.PaintOp{}.Add(gtx.Ops)
	}()
	fillRect(gtx, image.Rect(panelW-1, 0, panelW, H), whiteA(0x14))

	pad := gtx.Dp(unit.Dp(40))
	titleY := int(float64(H) * 0.30)
	_, brandH := u.drawBrandWordmark(gtx, pad, titleY, unit.Sp(88), unit.Sp(19), colText, colTextDim)
	subY := titleY + brandH + gtx.Dp(unit.Dp(16))
	u.drawTextRect(gtx, image.Rect(pad, subY, panelW-pad, subY+gtx.Sp(18)*3+gtx.Dp(unit.Dp(10))),
		i18n.T("Your library. Your server.")+"\n"+i18n.T("Nothing in between."),
		textOptions{size: 18, color: colTextDim, wrapWords: true})
	footH := gtx.Sp(13) * 3
	footY := H - gtx.Dp(unit.Dp(54)) - footH
	u.drawTextRect(gtx, image.Rect(pad, footY, panelW-pad, footY+footH),
		i18n.T("Aura Crossplatform plays a Navidrome or Subsonic library you already host."),
		textOptions{size: 13, color: colMuted, wrapWords: true})

	// Right side: the connect form.
	formX := panelW + gtx.Dp(unit.Dp(58))
	formW := W - formX - gtx.Dp(unit.Dp(58))
	if formW > gtx.Dp(unit.Dp(900)) {
		formW = gtx.Dp(unit.Dp(900))
	}
	if formW < gtx.Dp(unit.Dp(300)) {
		formW = W - panelW - gtx.Dp(unit.Dp(40))
		formX = panelW + gtx.Dp(unit.Dp(20))
	}
	fieldH := gtx.Dp(unit.Dp(44))
	labelH := gtx.Dp(unit.Dp(22))
	fieldGap := gtx.Dp(unit.Dp(14))
	titleH := gtx.Sp(47) + gtx.Dp(unit.Dp(18))
	rowH := labelH + fieldH + fieldGap
	note := u.connectNoteText(snap)
	noteH := 0
	if note != "" {
		noteH = gtx.Dp(unit.Dp(28)) + gtx.Dp(unit.Dp(14))
	}
	connectH := gtx.Dp(unit.Dp(46))
	demoH := gtx.Dp(unit.Dp(32))
	totalH := titleH + 2*rowH + (labelH + fieldH) + noteH + gtx.Dp(unit.Dp(18)) + connectH + gtx.Dp(unit.Dp(8)) + demoH
	startY := (H - totalH) / 2
	if startY < gtx.Dp(unit.Dp(40)) {
		startY = gtx.Dp(unit.Dp(40))
	}
	y := startY
	u.drawTextAt(gtx, formX, y, i18n.T("Connect your server"), textOptions{size: 47, color: colText, heading: true})
	y += titleH

	drawLabel := func(label string) {
		u.drawTextRect(gtx, image.Rect(formX, y, formX+formW, y+labelH), strings.ToUpper(label), textOptions{size: 12, color: colTextDim, bold: true})
		y += labelH
	}
	drawField := func(key, label, hint string, secret bool, width int) {
		drawLabel(label)
		withRect(gtx, image.Rect(formX, y, formX+width, y+fieldH), func(g layout.Context) layout.Dimensions {
			u.drawEditor(g, key, hint, width, fieldH, secret, th, 15, nil, func(v string) {
				if key == "welcome:pass" {
					u.connectFromWelcome()
				}
			}, nil, nil)
			return layout.Dimensions{Size: image.Pt(width, fieldH)}
		})
		y += fieldH + fieldGap
	}
	drawField("welcome:url", i18n.T("Server URL"), "https://demo.navidrome.org", false, formW)
	// Username and password share one row, as on the Mac.
	halfW := (formW - gtx.Dp(unit.Dp(16))) / 2
	ySave := y
	drawField("welcome:user", i18n.T("Username"), "username", false, halfW)
	// second column at the same row
	yRow := ySave
	y = yRow
	// draw password column manually beside the username
	u.drawTextRect(gtx, image.Rect(formX+halfW+gtx.Dp(unit.Dp(16)), yRow, formX+formW, yRow+labelH), strings.ToUpper(i18n.T("Password")), textOptions{size: 12, color: colTextDim, bold: true})
	pwX := formX + halfW + gtx.Dp(unit.Dp(16))
	pwY := yRow + labelH
	withRect(gtx, image.Rect(pwX, pwY, pwX+halfW, pwY+fieldH), func(g layout.Context) layout.Dimensions {
		u.drawEditor(g, "welcome:pass", "password", halfW, fieldH, true, th, 15, nil, func(v string) {
			u.connectFromWelcome()
		}, nil, nil)
		return layout.Dimensions{Size: image.Pt(halfW, fieldH)}
	})
	y = yRow + labelH + fieldH + fieldGap

	if note != "" {
		bannerH := gtx.Dp(unit.Dp(28))
		fillRRect(gtx, image.Rect(formX, y, formX+formW, y+bannerH), 8, color.NRGBA{R: 0xFF, G: 0x9F, B: 0x0A, A: 0x22})
		u.drawTextRow(gtx, image.Rect(formX+12, y, formX+formW-12, y+bannerH), note, textOptions{size: 13, color: colText})
		y += noteH
	}
	y += gtx.Dp(unit.Dp(4))
	withRect(gtx, image.Rect(formX, y, formX+formW, y+connectH), func(g layout.Context) layout.Dimensions {
		u.button(g, "welcome:connect", buttonSpec{Label: i18n.T("Connect"), W: formW, H: connectH, Accent: true, Disabled: snap.Connecting, TextSize: 16}, th, func() {
			u.connectFromWelcome()
		})
		return layout.Dimensions{Size: image.Pt(formW, connectH)}
	})
	y += connectH + gtx.Dp(unit.Dp(8))
	withRect(gtx, image.Rect(formX, y, formX+formW, y+demoH), func(g layout.Context) layout.Dimensions {
		u.button(g, "welcome:demo", buttonSpec{Label: i18n.T("Use demo server"), W: formW, H: demoH, Flat: true, TextSize: 14}, th, func() {
			u.setEditorText("welcome:url", "https://demo.navidrome.org")
			u.setEditorText("welcome:user", "demo")
			u.setEditorText("welcome:pass", "demo")
		})
		return layout.Dimensions{Size: image.Pt(formW, demoH)}
	})
}

func (u *UI) startedConnectNoteShown(snap appcore.Snapshot) bool { return false }

func (u *UI) connectNoteText(snap appcore.Snapshot) string {
	note := snap.ConnectNote
	if note == "" {
		return ""
	}
	switch note {
	case "Connecting to server...", "Connecting to saved server...", "Saved server is unreachable.", "Server URL and username are required.":
		return i18n.T(note)
	}
	if strings.HasPrefix(note, "Saved server is unreachable: ") {
		return i18n.Tf("Saved server is unreachable: %s", strings.TrimPrefix(note, "Saved server is unreachable: "))
	}
	if strings.HasPrefix(note, "Connection failed: ") {
		return i18n.Tf("Connection failed: %s", strings.TrimPrefix(note, "Connection failed: "))
	}
	return i18n.Tf("Connection failed: %s", note)
}

func (u *UI) connectFromWelcome() {
	if u.core.Snapshot().Connecting {
		return
	}
	url := strings.TrimSpace(u.editorText("welcome:url"))
	user := strings.TrimSpace(u.editorText("welcome:user"))
	pass := u.editorText("welcome:pass")
	u.core.StartConnect(url, user, pass)
}

// --- Sidebar ---

type navItem struct {
	label   string
	icon    string
	route   string
	section bool
}

func (u *UI) footerLabel(snap appcore.Snapshot) (string, bool) {
	normal := appcore.ServerDisplayName(snap.Server)
	if normal == "" {
		normal = i18n.T("No server")
	}
	note := snap.Note
	serverLine := snap.Server.URL + " / " + snap.Server.Username
	if note != "" && note != normal && note != serverLine && note != i18n.T("Not connected") {
		return i18n.T(note), true
	}
	return normal, false
}

func (u *UI) drawSidebar(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int, overlay bool) {
	if overlay {
		shadowRRect(gtx, image.Rect(0, 0, W, H), 0, gtx.Dp(unit.Dp(12)), 170)
		// When the sidebar is an overlay drawer on a narrow window it must be an
		// opaque panel; otherwise the page text shows through and collides with the
		// navigation labels.
		fillRect(gtx, image.Rect(0, 0, W, H), colBase)
		gradientRRect(gtx, image.Rect(0, 0, W, H), 0, colGlassTop, colGlassBot)
		fillRect(gtx, image.Rect(W-1, 0, W, H), surfaceA(0x18))
	} else {
		// The window's glow runs through the inline sidebar; a light wash keeps it
		// a step above the page.
		fillRect(gtx, image.Rect(0, 0, W, H), surfaceA(0x16))
		fillRect(gtx, image.Rect(W-1, 0, W, H), surfaceA(0x14))
	}

	// Keep row heights and paddings fixed in dp. Scaling them with window height
	// shrank the pills/spacing while icons and labels stayed full-size, which
	// made the gaps look cramped and uneven between entries.
	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	headerTop := dp(94)
	brandTop := headerTop - dp(4)
	_, sidebarBrandH := u.drawBrandWordmark(gtx, gtx.Dp(unit.Dp(14)), brandTop, unit.Sp(40), unit.Sp(10.5), colText, colTextDim)

	// History arrows always keep their fixed places (< back, > forward, collapse)
	// so the forward button never replaces the back button when history changes.
	btnSize := dp(26)
	collapseX := W - gtx.Dp(unit.Dp(12)) - btnSize
	placeIcon := func(key, icon string, x, y int, tint color.NRGBA, enabled bool, onClick func()) {
		withRect(gtx, image.Rect(x, y, x+btnSize, y+btnSize), func(g layout.Context) layout.Dimensions {
			_, c := u.clickable(g, key, func(ig layout.Context) layout.Dimensions {
				u.drawIconTintCentered(ig, image.Rect(0, 0, btnSize, btnSize), icon, 15, tint)
				return layout.Dimensions{Size: image.Pt(btnSize, btnSize)}
			}, func(ig layout.Context, sz image.Point, c *clickArea) {
				if enabled {
					fillHoverRRect(ig, image.Rectangle{Max: sz}, 7, hoverA(0x14), c.hoverT())
				}
			})
			if c.clicked && enabled {
				onClick()
			}
			return layout.Dimensions{Size: image.Pt(btnSize, btnSize)}
		})
	}
	iconY := headerTop + dp(10)
	backX := collapseX - 2*(btnSize+2)
	forwardX := collapseX - (btnSize + 2)
	backTint, forwardTint := colTextDim, colTextDim
	if !snap.CanBack {
		backTint = colFaint
	}
	if !snap.CanForward {
		forwardTint = colFaint
	}
	placeIcon("side:back", "chevron-left", backX, iconY, backTint, snap.CanBack, func() { u.core.GoHistory(-1) })
	placeIcon("side:forward", "chevron-right", forwardX, iconY, forwardTint, snap.CanForward, func() { u.core.GoHistory(1) })
	placeIcon("side:collapse", "sidebar", collapseX, iconY, colTextDim, true, func() { u.sidebarOpen = false })

	// Capsule search field in the sidebar.
	searchX := gtx.Dp(unit.Dp(14))
	searchY := brandTop + sidebarBrandH + dp(10)
	searchW := W - searchX*2
	searchH := dp(38)
	localSearch := image.Rect(searchX, searchY, searchX+searchW, searchY+searchH)
	withRect(gtx, localSearch, func(g layout.Context) layout.Dimensions {
		u.drawSidebarSearch(g, snap, th, localSearch.Dx(), localSearch.Dy())
		return layout.Dimensions{Size: localSearch.Size()}
	})
	base := u.sidebarRect.Min
	u.searchRect = localSearch.Add(base)

	navY := searchY + searchH + dp(12)
	serverRowH := dp(46)
	navH := H - navY - serverRowH - dp(4)
	if navH < 60 {
		navH = 60
	}
	items := []navItem{
		{label: i18n.T("Home"), icon: "home", route: "home"},
		{label: i18n.T("Made For You"), icon: "sparkle", route: "made"},
		{label: i18n.T("Radar"), icon: "radar", route: "radar"},
		{label: i18n.T("Wrapped"), icon: "grid", route: "wrapped"},
		{label: i18n.T("Library"), section: true},
		{label: i18n.T("Songs"), icon: "note", route: "songs"},
		{label: i18n.T("Playlists"), icon: "playlist", route: "playlists"},
		{label: i18n.T("Albums"), icon: "disc", route: "albums"},
		{label: i18n.T("Artists"), icon: "person", route: "artists"},
		{label: i18n.T("Favorites"), icon: "heart", route: "favorites"},
		{label: i18n.T("Downloads"), icon: "download", route: "downloads"},
	}
	withRect(gtx, image.Rect(0, navY, W, navY+navH), func(g layout.Context) layout.Dimensions {
		u.scrollArea(g, "side:nav:scroll", func(g layout.Context) layout.Dimensions {
			rowH := dp(38)
			y := dp(2)
			for _, item := range items {
				it := item
				if it.section {
					u.drawTextAt(g, gtx.Dp(unit.Dp(20)), y+dp(9), it.label, textOptions{size: 15, color: colMuted})
					y += dp(30) + dp(7)
					continue
				}
				r := image.Rect(gtx.Dp(unit.Dp(12)), y, W-gtx.Dp(unit.Dp(12)), y+rowH)
				activeRoot := snap.Route.Name == it.route
				selected := activeRoot
				if !activeRoot && (snap.Route.Name == "detail" || snap.Route.Name == "search" || snap.Route.Name == "settings") && u.sectionRoute == it.route {
					selected = true
				}
				key := fmt.Sprintf("side:nav:%s", it.route)
				withRect(g, r, func(rg layout.Context) layout.Dimensions {
					_, c := u.clickable(rg, key, func(ig layout.Context) layout.Dimensions {
						iconTint := th.accent
						textColor := colText
						if selected && activeRoot {
							iconTint = th.accentFg
							textColor = th.accentFg
						}
						u.drawIconTintAt(ig, gtx.Dp(unit.Dp(12)), (r.Dy()-18)/2, it.icon, 18, iconTint)
						u.drawTextRow(ig, image.Rect(gtx.Dp(unit.Dp(42)), 0, r.Dx()-8, r.Dy()), it.label, textOptions{size: 16, color: textColor})
						return layout.Dimensions{Size: r.Size()}
					}, func(ig layout.Context, size image.Point, c *clickArea) {
						rr := image.Rectangle{Max: size}
						if selected && activeRoot {
							// soft accent glow then solid pill, as the macOS sidebar selection
							fillRRect(ig, image.Rect(-2, -2, size.X+2, size.Y+2), 12, withAlpha(th.accent, 0x28))
							fillRRect(ig, rr, 10, th.accent)
						} else if selected {
							fillRRect(ig, rr, 10, surfaceA(0x26))
						} else if c.hoverT() > 0.001 {
							fillHoverRRect(ig, rr, 10, hoverA(0x14), c.hoverT())
						}
					})
					if c.clicked && it.route != "" {
						u.core.SelectRoute(it.route)
						if u.narrow {
							u.sidebarOpen = false
						}
					}
					return layout.Dimensions{Size: r.Size()}
				})
				y += rowH + dp(2)
			}
			return layout.Dimensions{Size: image.Pt(W, y+8)}
		})
		return layout.Dimensions{Size: image.Pt(W, navH)}
	})

	// Footer: server picker (status dot + name + chevrons) and the settings gear.
	sy := H - serverRowH
	gearSize := dp(26)
	gearLocal := image.Rect(W-gtx.Dp(unit.Dp(12))-gearSize, sy+(serverRowH-gearSize)/2, W-gtx.Dp(unit.Dp(12)), sy+(serverRowH-gearSize)/2+gearSize)
	pillLocal := image.Rect(gtx.Dp(unit.Dp(8)), sy+dp(2), gearLocal.Min.X-dp(4), sy+serverRowH-dp(2))
	u.serverPillRect = pillLocal.Add(base)
	label, isStatus := u.footerLabel(snap)
	withRect(gtx, pillLocal, func(g layout.Context) layout.Dimensions {
		pw, ph := pillLocal.Dx(), pillLocal.Dy()
		_, c := u.clickable(g, "side:server-pill", func(ig layout.Context) layout.Dimensions {
			dotColor := color.NRGBA{R: 0x32, G: 0xD7, B: 0x4B, A: 0xFF}
			if !snap.Connected {
				dotColor = color.NRGBA{R: 0xFF, G: 0x9F, B: 0x0A, A: 0xFF}
			}
			if isStatus {
				dotColor = color.NRGBA{R: 0xFF, G: 0x9F, B: 0x0A, A: 0xFF}
			}
			fillRRect(ig, image.Rect(gtx.Dp(unit.Dp(10)), (ph-8)/2, gtx.Dp(unit.Dp(10))+8, (ph+8)/2), 4, dotColor)
			textColor := colText
			if isStatus {
				textColor = colTextDim
			}
			u.drawTextRow(ig, image.Rect(gtx.Dp(unit.Dp(26)), 0, pw-gtx.Dp(unit.Dp(24)), ph), label, textOptions{size: 14, color: textColor})
			drawChevronUpDown(ig, image.Rect(pw-gtx.Dp(unit.Dp(22)), (ph-12)/2, pw-gtx.Dp(unit.Dp(10)), (ph+12)/2), colMuted)
			return layout.Dimensions{Size: image.Pt(pw, ph)}
		}, func(ig layout.Context, size image.Point, c *clickArea) {
			fillHoverRRect(ig, image.Rectangle{Max: size}, 8, hoverA(0x14), c.hoverT())
		})
		if c.clicked {
			u.serverMenuOpen = !u.serverMenuOpen
			u.trackMenuOpen = false
			u.tunerOpen = false
			u.suggestHidden = true
			u.suggestions = nil
		}
		return layout.Dimensions{Size: image.Pt(pw, ph)}
	})
	withRect(gtx, gearLocal, func(g layout.Context) layout.Dimensions {
		_, c := u.clickable(g, "side:gear", func(ig layout.Context) layout.Dimensions {
			u.drawIconTintCentered(ig, image.Rectangle{Max: image.Pt(gearSize, gearSize)}, "gear", 16, colTextDim)
			return layout.Dimensions{Size: image.Pt(gearSize, gearSize)}
		}, func(ig layout.Context, size image.Point, c *clickArea) {
			fillHoverRRect(ig, image.Rectangle{Max: size}, 7, hoverA(0x14), c.hoverT())
		})
		if c.clicked {
			u.serverMenuOpen = false
			u.core.OpenSettings()
		}
		return layout.Dimensions{Size: image.Pt(gearSize, gearSize)}
	})
}

// --- Root layout helpers ---

func withRect(gtx layout.Context, r image.Rectangle, fn func(layout.Context) layout.Dimensions) layout.Dimensions {
	if r.Dx() <= 0 || r.Dy() <= 0 {
		return layout.Dimensions{}
	}
	gtx.Constraints = layout.Exact(r.Size())
	tr := op.Offset(r.Min).Push(gtx.Ops)
	d := fn(gtx)
	tr.Pop()
	return d
}

func (u *UI) drawPlaceholderPage(gtx layout.Context, snap appcore.Snapshot, th uiTheme, w int) layout.Dimensions {
	_ = snap
	_ = th
	_ = w
	return layout.Dimensions{}
}

// silence unused imports in this file if refactored
var (
	_ = key.NameSpace
	_ = widget.Editor{}
)
