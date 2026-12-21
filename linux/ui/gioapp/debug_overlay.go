package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"time"

	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/unit"
)

// updateDebugFPS keeps a half-second rolling average of rendered frame rate.
func (u *UI) updateDebugFPS(now time.Time) {
	if now.IsZero() {
		return
	}
	if u.debugLastFrame.IsZero() {
		u.debugLastFrame = now
		return
	}
	dt := now.Sub(u.debugLastFrame)
	if dt <= 0 {
		return
	}
	u.debugLastFrame = now
	if dt > 2*time.Second {
		u.debugFPSAccum = 0
		u.debugFPSCount = 0
		return
	}
	u.debugFPSAccum += dt
	u.debugFPSCount++
	if u.debugFPSAccum >= 500*time.Millisecond {
		if sec := u.debugFPSAccum.Seconds(); sec > 0 {
			u.debugFPS = float64(u.debugFPSCount) / sec
		}
		u.debugFPSAccum = 0
		u.debugFPSCount = 0
	}
}

func debugGPULabel(sample debugPlatformSample) string {
	if !sample.GPULoadOK {
		return "n/a"
	}
	load := sample.GPULoad
	if load < 0 {
		load = 0
	} else if load > 100 {
		load = 100
	}
	return fmt.Sprintf("%.0f%%", load)
}

func debugVRAMLabel(sample debugPlatformSample) string {
	if !sample.VRAMOK {
		return "n/a"
	}
	if sample.VRAMTotal > 0 {
		return fmt.Sprintf("%s / %s", formatBytes(int64(sample.VRAMUsed)), formatBytes(int64(sample.VRAMTotal)))
	}
	return formatBytes(int64(sample.VRAMUsed))
}

func debugRAMLabel(sample debugPlatformSample) string {
	if !sample.RAMOK {
		return "n/a"
	}
	return formatBytes(int64(sample.RAMBytes))
}

func debugOverlayLines(fps float64, sample debugPlatformSample) [4]string {
	return [4]string{
		fmt.Sprintf("FPS   %.1f", fps),
		fmt.Sprintf("GPU   %s", debugGPULabel(sample)),
		fmt.Sprintf("VRAM  %s", debugVRAMLabel(sample)),
		fmt.Sprintf("RAM   %s", debugRAMLabel(sample)),
	}
}

func (u *UI) drawDebugOverlay(gtx layout.Context, w, h int) {
	if !u.debugEnabled || w <= 0 || h <= 0 {
		return
	}
	var sample debugPlatformSample
	if u.debugSampler != nil {
		sample = u.debugSampler.snapshot()
	}
	lines := debugOverlayLines(u.debugFPS, sample)
	pad := gtx.Dp(unit.Dp(10))
	lineH := gtx.Sp(12) + gtx.Dp(unit.Dp(4))
	panelW := gtx.Dp(unit.Dp(220))
	x := gtx.Dp(unit.Dp(12))
	y := gtx.Dp(unit.Dp(12))
	if maxW := w - 2*x; panelW > maxW {
		panelW = maxW
	}
	panelH := pad*2 + lineH*len(lines)
	if maxH := h - 2*y; panelH > maxH {
		panelH = maxH
	}
	if panelW <= 0 || panelH <= 0 {
		return
	}
	panel := image.Rect(x, y, x+panelW, y+panelH)
	fillRRect(gtx, panel, gtx.Dp(unit.Dp(9)), color.NRGBA{R: 0x08, G: 0x08, B: 0x0C, A: 0xD8})
	strokeRRect(gtx, image.Rect(panel.Min.X, panel.Min.Y, panel.Max.X-1, panel.Max.Y-1), gtx.Dp(unit.Dp(9)), 1, color.NRGBA{R: 0xFF, G: 0xFF, B: 0xFF, A: 0x28})
	textW := panelW - 2*pad
	if textW <= 0 {
		return
	}
	textCol := color.NRGBA{R: 0xF2, G: 0xF2, B: 0xF4, A: 0xFF}
	for i, line := range lines {
		ty := y + pad + i*lineH
		if ty+lineH > y+panelH-pad/2 {
			break
		}
		tg := gtx
		tg.Constraints = layout.Constraints{Min: image.Pt(textW, 0), Max: image.Pt(textW, 1<<18)}
		tr := op.Offset(image.Pt(x+pad, ty)).Push(gtx.Ops)
		u.drawMonoText(tg, line, 11, textCol, 1)
		tr.Pop()
	}
}
