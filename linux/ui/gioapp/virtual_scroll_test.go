package gioapp

import (
	"fmt"
	"image"
	"strings"
	"testing"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"

	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/unit"
)

func TestQueueVisibleRangeKeepsFourRowBuffer(t *testing.T) {
	start, end := queueVisibleRange(100, 200, 50, 10, virtualListBufferRows)
	if start != 16 || end != 29 {
		t.Fatalf("range = [%d,%d), want [16,29)", start, end)
	}
	start, end = queueVisibleRange(100, 0, 50, 10, virtualListBufferRows)
	if start != 0 || end != 9 {
		t.Fatalf("top range = [%d,%d), want [0,9)", start, end)
	}
	start, end = queueVisibleRange(100, 99999, 50, 10, virtualListBufferRows)
	if start != 0 || end != 0 {
		t.Fatalf("past-end range = [%d,%d), want [0,0)", start, end)
	}
}

func TestLyricVisibleRangeKeepsFourLineBuffer(t *testing.T) {
	const n = 100
	heights := make([]int, n)
	for i := range heights {
		heights[i] = 10
	}
	start, end, startY := lyricVisibleRange(heights, 5, 100, 600, 100, virtualListBufferRows)
	// Line i starts at 100 + 15*i. At off=600 the first visible line is 33
	// (595..605), lines 33..39 are on screen, so with a 4-line buffer the
	// rendered range is 29..43 inclusive.
	if start != 29 || end != 44 {
		t.Fatalf("range = [%d,%d), want [29,44)", start, end)
	}
	if wantY := 100 + 29*15; startY != wantY {
		t.Fatalf("startY = %d, want %d", startY, wantY)
	}
}

func TestQueuePaneVirtualizesLongQueue(t *testing.T) {
	defer applyThemePalette(false)
	u, core := newTrackInfoTestUI(t)
	snap := core.Snapshot()
	const n = 200
	for i := 0; i < n; i++ {
		snap.Queue = append(snap.Queue, subsonic.Song{ID: fmt.Sprintf("s%d", i), Title: fmt.Sprintf("Song %d", i), Duration: 180})
	}
	th := makeTheme(snap)
	u.frameID++
	var ops op.Ops
	gtx := layout.Context{
		Ops:         &ops,
		Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
		Constraints: layout.Exact(image.Pt(400, 600)),
	}
	u.queuePaneContent(gtx, snap, th, 400, 600)
	rows := 0
	for key := range u.clicks {
		if len(key) > len("queue:row:") && key[:len("queue:row:")] == "queue:row:" {
			rows++
		}
	}
	if rows == 0 || rows > 30 {
		t.Fatalf("rendered queue rows = %d, want 1..30 for a 600px viewport with 4-row buffer", rows)
	}
}

func TestLyricsPaneVirtualizesLongLyrics(t *testing.T) {
	defer applyThemePalette(false)
	u, core := newTrackInfoTestUI(t)
	snap := core.Snapshot()
	const n = 160
	lines := make([]appcore.LyricLine, n)
	for i := range lines {
		lines[i] = appcore.LyricLine{Time: float64(i), Text: fmt.Sprintf("Line %d", i)}
	}
	snap.Lyrics = appcore.LyricsState{Doc: appcore.LyricsDocument{Timed: true, Lines: lines}, TrackKey: "track"}
	u.lyricManual["pane:lyrics"] = time.Now()
	th := makeTheme(snap)
	u.frameID++
	var ops op.Ops
	gtx := layout.Context{
		Ops:         &ops,
		Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
		Constraints: layout.Exact(image.Pt(400, 600)),
		Now:         time.Now(),
	}
	u.lyricsView(gtx, snap, th, "pane:lyrics", 400, 600, true)
	rows := 0
	for key := range u.clicks {
		if len(key) > len("lyric:pane:lyrics:") && key[:len("lyric:pane:lyrics:")] == "lyric:pane:lyrics:" {
			rows++
		}
	}
	if rows == 0 || rows > 30 {
		t.Fatalf("rendered lyric lines = %d, want 1..30 for a 600px viewport with 4-line buffer", rows)
	}
}

func TestFullscreenLyricsVirtualizesLongLyrics(t *testing.T) {
	defer applyThemePalette(false)
	u, core := newTrackInfoTestUI(t)
	snap := core.Snapshot()
	const n = 160
	lines := make([]appcore.LyricLine, n)
	for i := range lines {
		lines[i] = appcore.LyricLine{Time: float64(i), Text: fmt.Sprintf("Line %d", i)}
	}
	snap.Lyrics = appcore.LyricsState{Doc: appcore.LyricsDocument{Timed: true, Lines: lines}, TrackKey: "track"}
	u.lyricManual["np:lyrics"] = time.Now()
	th := makeTheme(snap)
	u.frameID++
	var ops op.Ops
	gtx := layout.Context{
		Ops:         &ops,
		Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
		Constraints: layout.Exact(image.Pt(700, 600)),
		Now:         time.Now(),
	}
	u.nowPlayingLyricsSheet(gtx, snap, th, "np:lyrics", 700, 600)
	rows := 0
	for key := range u.clicks {
		if len(key) > len("lyric:np:lyrics:") && key[:len("lyric:np:lyrics:")] == "lyric:np:lyrics:" {
			rows++
		}
	}
	if rows == 0 || rows > 40 {
		t.Fatalf("rendered fullscreen lyric lines = %d, want 1..40 for a 600px viewport with 4-line buffer", rows)
	}
}

func TestVisibleItemRangeUsesBufferAroundViewport(t *testing.T) {
	start, end := visibleItemRange(100, 20, 10, 500, 50, 4)
	if start != 44 || end != 57 {
		t.Fatalf("range = [%d,%d), want [44,57)", start, end)
	}
	start, end = visibleItemRange(10, 0, 40, 4000, 300, 4)
	if start != 0 || end != 0 {
		t.Fatalf("past-end range = [%d,%d), want [0,0)", start, end)
	}
}

func TestVStackTracksChildOrigin(t *testing.T) {
	u := &UI{}
	var origins []int
	mk := func(h int) layout.Widget {
		return func(gtx layout.Context) layout.Dimensions {
			origins = append(origins, u.layoutOriginY)
			return layout.Dimensions{Size: image.Pt(100, h)}
		}
	}
	var ops op.Ops
	gtx := layout.Context{Ops: &ops, Constraints: layout.Exact(image.Pt(100, 200)), Metric: unit.Metric{PxPerDp: 1, PxPerSp: 1}}
	u.layoutOriginY = 17
	u.vstack(5, mk(30), mk(20), mk(10))(gtx)
	want := []int{17, 52, 77}
	for i := range want {
		if origins[i] != want[i] {
			t.Fatalf("origins = %v, want %v", origins, want)
		}
	}
	if u.layoutOriginY != 17 {
		t.Fatalf("origin not restored: %d", u.layoutOriginY)
	}
}

func TestSongTableCullsOffscreenRows(t *testing.T) {
	defer applyThemePalette(false)
	u, core := newTrackInfoTestUI(t)
	snap := core.Snapshot()
	const n = 200
	songs := make([]subsonic.Song, n)
	for i := range songs {
		songs[i] = subsonic.Song{ID: fmt.Sprintf("s%d", i), Title: fmt.Sprintf("Song %d", i), Duration: 180}
	}
	u.renderViewportActive = true
	u.renderViewportOff = 2000
	u.renderViewportH = 400
	u.layoutOriginY = 0
	th := makeTheme(snap)
	u.frameID++
	var ops op.Ops
	gtx := layout.Context{Ops: &ops, Metric: unit.Metric{PxPerDp: 1, PxPerSp: 1}, Constraints: layout.Exact(image.Pt(800, 1<<20))}
	u.songTableWidgetWithPlay("tbl", songs, false, th, snap, nil, nil)(gtx)
	rows := 0
	for key := range u.clicks {
		if strings.HasPrefix(key, "tbl:") && strings.Count(key, ":") == 1 {
			rows++
		}
	}
	if rows == 0 || rows > 30 {
		t.Fatalf("rendered table rows = %d, want 1..30", rows)
	}
	if u.clicks["tbl:0"] != nil {
		t.Fatal("row 0 should be culled while scrolled far down")
	}
	if u.clicks["tbl:49"] == nil {
		t.Fatal("visible row 49 should be rendered")
	}
}

func TestAlbumGridCullsOffscreenRows(t *testing.T) {
	defer applyThemePalette(false)
	u, core := newTrackInfoTestUI(t)
	snap := core.Snapshot()
	const n = 200
	albums := make([]subsonic.Album, n)
	for i := range albums {
		albums[i] = subsonic.Album{ID: fmt.Sprintf("a%d", i), Name: fmt.Sprintf("Album %d", i), SongCount: 10}
	}
	u.renderViewportActive = true
	u.renderViewportOff = 4000
	u.renderViewportH = 500
	u.layoutOriginY = 0
	th := makeTheme(snap)
	u.frameID++
	var ops op.Ops
	gtx := layout.Context{Ops: &ops, Metric: unit.Metric{PxPerDp: 1, PxPerSp: 1}, Constraints: layout.Exact(image.Pt(800, 1<<20))}
	u.albumGrid(gtx, "test", albums, th, snap)
	cards := 0
	for key := range u.clicks {
		if strings.HasPrefix(key, "test:album:") && !strings.HasSuffix(key, ":play") {
			cards++
		}
	}
	if cards == 0 || cards > 60 {
		t.Fatalf("rendered album cards = %d, want 1..60", cards)
	}
	if u.clicks["test:album:0:a0"] != nil {
		t.Fatal("first album card should be culled far below the viewport")
	}
}
