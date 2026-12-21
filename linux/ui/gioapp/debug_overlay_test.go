package gioapp

import (
	"image"
	"strings"
	"testing"
	"time"

	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/unit"
)

func TestDebugFlagParsing(t *testing.T) {
	if !debugFlagEnabled([]string{"--debug"}) {
		t.Fatal("--debug should enable debug mode")
	}
	if !debugFlagEnabled([]string{"-debug"}) {
		t.Fatal("-debug should enable debug mode")
	}
	if debugFlagEnabled([]string{"--other", "debug"}) {
		t.Fatal("unrelated arguments should not enable debug mode")
	}
}

func TestDebugOverlayLabels(t *testing.T) {
	sample := debugPlatformSample{
		GPULoad: 23.4, GPULoadOK: true,
		VRAMUsed: 2 * 1024 * 1024 * 1024, VRAMTotal: 8 * 1024 * 1024 * 1024, VRAMOK: true,
		RAMBytes: 256 * 1024 * 1024, RAMOK: true,
	}
	lines := debugOverlayLines(59.94, sample)
	if !strings.Contains(lines[0], "59.9") || !strings.Contains(lines[1], "23%") ||
		!strings.Contains(lines[2], "2.0 GB") || !strings.Contains(lines[3], "256.0 MB") {
		t.Fatalf("overlay lines = %#v", lines)
	}
	empty := debugOverlayLines(0, debugPlatformSample{})
	for _, line := range empty[1:] {
		if !strings.Contains(line, "n/a") {
			t.Fatalf("missing n/a in %q", line)
		}
	}
}

func TestUpdateDebugFPS(t *testing.T) {
	u := &UI{}
	start := time.Unix(100, 0)
	u.updateDebugFPS(start)
	for i := 1; i <= 40; i++ {
		u.updateDebugFPS(start.Add(time.Duration(i) * (time.Second / 60)))
	}
	if u.debugFPS < 59 || u.debugFPS > 61 {
		t.Fatalf("fps = %v, want about 60", u.debugFPS)
	}
}

func TestDrawDebugOverlaySmoke(t *testing.T) {
	u, core := newTrackInfoTestUI(t)
	u.debugEnabled = true
	u.debugFPS = 60
	u.debugSampler = &debugSampler{stats: debugPlatformSample{
		GPULoad: 15, GPULoadOK: true,
		VRAMUsed: 512 * 1024 * 1024, VRAMOK: true,
		RAMBytes: 128 * 1024 * 1024, RAMOK: true,
	}}
	_ = core.Snapshot()
	var ops op.Ops
	gtx := layout.Context{
		Ops:         &ops,
		Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
		Constraints: layout.Exact(image.Pt(800, 600)),
	}
	u.drawDebugOverlay(gtx, 800, 600)
}
