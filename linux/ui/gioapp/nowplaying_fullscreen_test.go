package gioapp

import (
	"image"
	"testing"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"

	"gioui.org/f32"
	"gioui.org/io/input"
	"gioui.org/io/pointer"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/unit"
)

func TestNowPlayingTransitionSlidesFromBottom(t *testing.T) {
	op0, off0 := nowPlayingTransition(0, 700)
	if op0 != 0 || off0 != 700 {
		t.Fatalf("start transition = %v, %d", op0, off0)
	}
	mid, midOff := nowPlayingTransition(0.5, 700)
	if mid <= 0 || mid >= 1 || midOff <= 0 || midOff >= 700 {
		t.Fatalf("mid transition = %v, %d", mid, midOff)
	}
	op1, off1 := nowPlayingTransition(1, 700)
	if op1 != 1 || off1 != 0 {
		t.Fatalf("settled transition = %v, %d", op1, off1)
	}
}

func TestNowPlayingCloseButtonClosesOverlay(t *testing.T) {
	defer applyThemePalette(false)
	u, core := newTrackInfoTestUI(t)
	u.npAlpha = 1
	u.nowPlayingOpen = true
	snap := core.Snapshot()
	snap.CurrentSong = &subsonic.Song{ID: "s1", Title: "Song", Artist: "Artist"}
	snap.Lyrics = appcore.LyricsState{Doc: appcore.LyricsDocument{Timed: true, Lines: []appcore.LyricLine{{Time: 0, Text: "Line"}}}}
	th := makeTheme(snap)
	const W, H = 1000, 650
	var router input.Router
	render := func() {
		u.frameID++
		var ops op.Ops
		gtx := layout.Context{
			Ops:         &ops,
			Source:      router.Source(),
			Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
			Constraints: layout.Exact(image.Pt(W, H)),
		}
		u.drawNowPlaying(gtx, snap, th, W, H)
		router.Frame(&ops)
	}
	render()
	if u.clicks["np:close"] == nil {
		t.Fatal("close button was not laid out")
	}
	closeAt := f32.Pt(float32(W-22-15), float32(22+15))
	router.Queue(pointer.Event{Kind: pointer.Press, Source: pointer.Mouse, Buttons: pointer.ButtonPrimary, Position: closeAt})
	render()
	router.Queue(pointer.Event{Kind: pointer.Release, Source: pointer.Mouse, Buttons: pointer.ButtonPrimary, Position: closeAt})
	render()
	if u.nowPlayingOpen {
		t.Fatal("close button did not close Now Playing")
	}
}

func TestNowPlayingTransitionMovesWholeView(t *testing.T) {
	// At half transition the whole view is translated down and clipped, so it
	// slides in from below the player bar instead of just fading in place.
	opacity, offset := nowPlayingTransition(0.5, 500)
	if opacity <= 0 || opacity >= 1 || offset <= 0 {
		t.Fatalf("unexpected transition state: opacity=%v offset=%d", opacity, offset)
	}
}
