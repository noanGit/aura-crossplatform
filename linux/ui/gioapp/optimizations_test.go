package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"image/png"
	"os"
	"path/filepath"
	"testing"
	"time"

	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/unit"
)

func TestLyricVisibleRangeLayoutMatchesLegacy(t *testing.T) {
	heights := make([]int, 80)
	for i := range heights {
		heights[i] = 12 + (i*7)%31
	}
	const spacing = 9
	offsets := make([]int, len(heights)+1)
	for i, h := range heights {
		offsets[i+1] = offsets[i] + h + spacing
	}
	lyr := lyricLayout{heights: heights, offsets: offsets}
	for _, top := range []int{0, 50, 180} {
		for _, off := range []int{0, 100, 600, 2400, 99999} {
			for _, vh := range []int{100, 400, 900} {
				gotS, gotE, gotY := lyricVisibleRange(heights, spacing, top, off, vh, virtualListBufferRows)
				wantS, wantE, wantY := lyricVisibleRangeLayout(lyr, top, off, vh, virtualListBufferRows)
				if gotS != wantS || gotE != wantE || gotY != wantY {
					t.Fatalf("top=%d off=%d vh=%d: layout=(%d,%d,%d) legacy=(%d,%d,%d)",
						top, off, vh, wantS, wantE, wantY, gotS, gotE, gotY)
				}
			}
		}
	}
}

func TestLRUEvictsLeastRecentlyUsed(t *testing.T) {
	c := newLRU[string, int](2)
	c.put("a", 1)
	c.put("b", 2)
	if _, ok := c.get("a"); !ok {
		t.Fatal("a missing")
	}
	c.put("c", 3)
	if _, ok := c.get("b"); ok {
		t.Fatal("least recently used entry b was not evicted")
	}
	if v, ok := c.get("a"); !ok || v != 1 {
		t.Fatalf("recently used a = %d, %v", v, ok)
	}
}

func TestAsyncImageStoreNotifiesAndCaches(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "cover.png")
	f, err := os.Create(path)
	if err != nil {
		t.Fatal(err)
	}
	img := image.NewNRGBA(image.Rect(0, 0, 16, 16))
	for y := 0; y < 16; y++ {
		for x := 0; x < 16; x++ {
			img.SetNRGBA(x, y, color.NRGBA{R: 200, G: 50, B: 90, A: 255})
		}
	}
	if err := png.Encode(f, img); err != nil {
		f.Close()
		t.Fatal(err)
	}
	if err := f.Close(); err != nil {
		t.Fatal(err)
	}
	store := newImageStore()
	store.async = true
	ready := make(chan struct{}, 1)
	store.onReady = func() {
		select {
		case ready <- struct{}{}:
		default:
		}
	}
	if e := store.cover(path); e != nil {
		t.Fatal("async cover should not decode synchronously")
	}
	select {
	case <-ready:
	case <-time.After(3 * time.Second):
		t.Fatal("async cover did not notify completion")
	}
	e := store.cover(path)
	if e == nil || e.size != image.Pt(16, 16) {
		t.Fatalf("decoded async cover = %+v", e)
	}
}

func TestSettingsVirtualRowsCullOffscreen(t *testing.T) {
	u := &UI{clicks: map[string]*clickArea{}}
	u.renderViewportActive = true
	u.renderViewportOff = 2000
	u.renderViewportH = 200
	u.layoutOriginY = 0
	widget := u.settingsVirtualRows(100, 40, 10, func(gtx layout.Context, idx int) layout.Dimensions {
		_, c := u.clickable(gtx, fmt.Sprintf("row:%d", idx), func(g layout.Context) layout.Dimensions {
			return layout.Dimensions{Size: g.Constraints.Max}
		}, nil)
		_ = c
		return layout.Dimensions{Size: gtx.Constraints.Max}
	})
	var ops op.Ops
	gtx := layout.Context{
		Ops:         &ops,
		Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
		Constraints: layout.Exact(image.Pt(300, 1<<20)),
	}
	dims := widget(gtx)
	if dims.Size.Y != 100*40+99*10 {
		t.Fatalf("total height = %d", dims.Size.Y)
	}
	if len(u.clicks) == 0 || len(u.clicks) > 16 {
		t.Fatalf("rendered rows = %d, want a small buffered window", len(u.clicks))
	}
	if u.clicks["row:0"] != nil {
		t.Fatal("offscreen first row was rendered")
	}
}
