package gioapp

import (
	"image"
	"math"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/unit"
)

// The greeting borrows the motion language of the official app: a short
// fade-and-rise on arrival, a soft crossfade with a few points of drift when
// the salutation changes (time of day, language, or title setting), and only
// the fade when motion is reduced. Everything is timestamp-driven, so frames
// drawn for unrelated reasons never restart the animation.
const (
	greetingTitleSp    = unit.Sp(90)
	greetingStatsSp    = unit.Sp(15)
	greetingStatsGapDP = 2.0

	greetingEnterTitleDur     = 520 * time.Millisecond
	greetingEnterStatsDelay   = 100 * time.Millisecond
	greetingEnterStatsDur     = 400 * time.Millisecond
	greetingEnterReducedDur   = 160 * time.Millisecond
	greetingEnterTitleRiseDP  = 14.0
	greetingEnterStatsRiseDP  = 10.0
	greetingTransitionDur     = 420 * time.Millisecond
	greetingTransitionReduced = 180 * time.Millisecond
	greetingTransitionRiseDP  = 10.0
)

type greetingAnimState struct {
	seen      bool
	lastFrame uint64
	measuredW int

	title  string
	titleH int
	stats  string
	statsH int

	fromTitle  string
	fromTitleH int
	fromStats  string
	fromStatsH int

	transStart   time.Time
	transActive  bool
	transReduced bool

	enterStart   time.Time
	enterReduced bool
}

func normalizeGreetingStyle(style string) string {
	switch v := strings.ToLower(strings.TrimSpace(style)); v {
	case "none", "custom", "server", "home":
		return v
	default:
		return "server"
	}
}

func resolveGreetingTitle(style, custom, greeting string) string {
	switch normalizeGreetingStyle(style) {
	case "none":
		return ""
	case "custom":
		if text := strings.TrimSpace(custom); text != "" {
			return text
		}
	}
	return greeting
}

func greetingHourKey(hour int) string {
	hour %= 24
	if hour < 0 {
		hour += 24
	}
	switch {
	case hour < 5 || hour >= 22:
		return "Good night"
	case hour < 12:
		return "Good morning"
	case hour < 17:
		return "Good afternoon"
	default:
		return "Good evening"
	}
}

func greetingText() string {
	return i18n.T(greetingHourKey(time.Now().Hour()))
}

func greetingStatsText(snap appcore.Snapshot, style string) string {
	parts := make([]string, 0, 4)
	if normalizeGreetingStyle(style) == "server" {
		if name := appcore.ServerDisplayName(snap.Server); name != "" {
			parts = append(parts, name)
		}
	}
	if snap.Cfg.ShowStatsOnHome {
		if n := len(snap.LibrarySongs); n > 0 {
			parts = append(parts, i18n.NSongs(n))
		}
		if n := len(snap.LibraryAlbums); n > 0 {
			parts = append(parts, i18n.NAlbums(n))
		}
		if n := len(snap.Playlists); n > 0 {
			parts = append(parts, i18n.NPlaylists(n))
		}
	}
	return strings.Join(parts, "  ·  ")
}

func motionReduced(motion string) bool {
	switch strings.ToLower(strings.TrimSpace(motion)) {
	case "reduced", "reduce", "minimal", "low", "off", "none", "calm":
		return true
	default:
		return false
	}
}

func smoothMotion01(t float64) float64 {
	t = clamp01(t)
	return t * t * (3 - 2*t)
}

func easeOutCubic01(t float64) float64 {
	t = clamp01(t)
	u := 1 - t
	return 1 - u*u*u
}

func lerpInt(a, b int, t float64) int {
	t = clamp01(t)
	return a + int(math.Round(float64(b-a)*t))
}

// greetingEntranceSample returns the opacity and normalized rise (1 = still
// below its resting place, 0 = settled) for the title and the stats line.
func greetingEntranceSample(elapsed time.Duration, reduced bool) (titleAlpha, titleRise, statsAlpha, statsRise float64) {
	seconds := elapsed.Seconds()
	if seconds < 0 {
		seconds = 0
	}
	if reduced {
		dur := greetingEnterReducedDur.Seconds()
		t := smoothMotion01(seconds / dur)
		return t, 0, t, 0
	}
	titleT := clamp01(seconds / greetingEnterTitleDur.Seconds())
	statsT := clamp01((seconds - greetingEnterStatsDelay.Seconds()) / greetingEnterStatsDur.Seconds())
	return smoothMotion01(titleT), 1 - easeOutCubic01(titleT),
		smoothMotion01(statsT), 1 - easeOutCubic01(statsT)
}

// greetingTransitionSample returns the outgoing/incoming opacities and the
// normalized upward/downward drift for a crossfade at progress p (0..1).
func greetingTransitionSample(p float64, reduced bool) (outAlpha, inAlpha, outRise, inRise float64) {
	p = clamp01(p)
	s := smoothMotion01(p)
	outAlpha = 1 - s
	inAlpha = s
	if reduced {
		return outAlpha, inAlpha, 0, 0
	}
	outRise = easeOutCubic01(clamp01(p / 0.75))
	inRise = 1 - easeOutCubic01(clamp01((p-0.08)/0.92))
	return outAlpha, inAlpha, outRise, inRise
}

func (u *UI) measureGreetingTitle(gtx layout.Context, txt string, width int) int {
	if txt == "" || width <= 10 {
		return 0
	}
	g := gtx
	g.Constraints = layout.Constraints{
		Min: image.Pt(width, 0),
		Max: image.Pt(width, 1<<24),
	}
	macro := op.Record(gtx.Ops)
	d := u.drawText(g, txt, textOptions{size: greetingTitleSp, color: colText, heading: true})
	macro.Stop()
	return d.Size.Y
}

func (u *UI) measureGreetingStats(gtx layout.Context, txt string, width int) int {
	if txt == "" || width <= 10 {
		return 0
	}
	macro := op.Record(gtx.Ops)
	d := u.drawTextFlow(gtx, 0, 0, width, txt, textOptions{size: greetingStatsSp, color: colTextDim})
	macro.Stop()
	return d.Size.Y
}

func (u *UI) drawGreetingTitleLayer(gtx layout.Context, width int, txt string, alpha float64, offsetY int) {
	alpha = clamp01(alpha)
	if txt == "" || alpha <= 0.002 {
		return
	}
	g := gtx
	g.Constraints = layout.Constraints{
		Min: image.Pt(width, 0),
		Max: image.Pt(width, 1<<24),
	}
	tr := op.Offset(image.Pt(0, offsetY)).Push(gtx.Ops)
	u.drawText(g, txt, textOptions{
		size:    greetingTitleSp,
		color:   fadeAlpha(colText, float32(alpha)),
		heading: true,
	})
	tr.Pop()
}

func (u *UI) drawGreetingStatsLayer(gtx layout.Context, width, y int, txt string, alpha float64, offsetY int) {
	alpha = clamp01(alpha)
	if txt == "" || alpha <= 0.002 {
		return
	}
	u.drawTextFlow(gtx, 0, y+offsetY, width, txt, textOptions{
		size:  greetingStatsSp,
		color: fadeAlpha(colTextDim, float32(alpha)),
	})
}

// greetingClipRect pads the logical text box so display-font overhangs are not
// cut off. Vavin's descenders (for example the tail of "g") extend below the
// font's declared descent, which made the large greeting look cropped when
// clipped to its measured line height.
func greetingClipRect(gtx layout.Context, width, top, height int) image.Rectangle {
	padX := gtx.Dp(unit.Dp(3))
	padY := gtx.Dp(unit.Dp(10))
	return image.Rect(-padX, top-padY, width+padX, top+height+padY)
}

// homeGreetingWidget draws the time-of-day greeting and the quiet server/stats
// line beneath it. Its layout height follows the animated transition so the
// home sections below glide rather than jump when the text changes.
func (u *UI) homeGreetingWidget(snap appcore.Snapshot) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		gtx.Constraints.Min.X = gtx.Constraints.Max.X
		width := gtx.Constraints.Max.X
		style := normalizeGreetingStyle(snap.Cfg.HomeTitleStyle)
		targetTitle := resolveGreetingTitle(style, snap.Cfg.HomeCustomTitle, greetingText())
		targetStats := greetingStatsText(snap, style)
		reduced := motionReduced(snap.Cfg.Motion)

		st := &u.greeting
		now := gtx.Now
		if now.IsZero() {
			now = time.Now()
		}

		// First draw, or the Home page being shown again (its widget was not
		// called on at least one intervening frame): replay the subtle entrance
		// once from the current text instead of carrying an old crossfade over.
		reappeared := st.seen && st.lastFrame > 0 && u.frameID > st.lastFrame+1
		if !st.seen || reappeared {
			st.seen = true
			st.title = targetTitle
			st.stats = targetStats
			st.titleH = u.measureGreetingTitle(gtx, st.title, width)
			st.statsH = u.measureGreetingStats(gtx, st.stats, width)
			st.measuredW = width
			st.transActive = false
			st.enterStart = now
			st.enterReduced = reduced
		} else {
			if st.measuredW != width {
				st.measuredW = width
				st.titleH = u.measureGreetingTitle(gtx, st.title, width)
				st.statsH = u.measureGreetingStats(gtx, st.stats, width)
				if st.transActive {
					st.fromTitleH = u.measureGreetingTitle(gtx, st.fromTitle, width)
					st.fromStatsH = u.measureGreetingStats(gtx, st.fromStats, width)
				}
			}
			if st.title != targetTitle || st.stats != targetStats {
				st.fromTitle = st.title
				st.fromTitleH = st.titleH
				st.fromStats = st.stats
				st.fromStatsH = st.statsH
				st.title = targetTitle
				st.stats = targetStats
				st.titleH = u.measureGreetingTitle(gtx, st.title, width)
				st.statsH = u.measureGreetingStats(gtx, st.stats, width)
				st.transStart = now
				st.transActive = true
				st.transReduced = reduced
			}
		}
		st.lastFrame = u.frameID

		elapsed := now.Sub(st.enterStart)
		if elapsed < 0 {
			elapsed = 0
		}
		titleAlpha, titleRise, statsAlpha, statsRise := greetingEntranceSample(elapsed, st.enterReduced)
		enterDur := greetingEnterStatsDelay + greetingEnterStatsDur
		if st.enterReduced {
			enterDur = greetingEnterReducedDur
		}
		if elapsed < enterDur {
			u.needsAnimation = true
		}
		titleOffset := int(math.Round(titleRise * float64(gtx.Dp(unit.Dp(greetingEnterTitleRiseDP)))))
		statsOffset := int(math.Round(statsRise * float64(gtx.Dp(unit.Dp(greetingEnterStatsRiseDP)))))

		if st.transActive {
			p := 1.0
			if !st.transStart.IsZero() && !now.Before(st.transStart) {
				dur := greetingTransitionDur
				if st.transReduced {
					dur = greetingTransitionReduced
				}
				p = clamp01(now.Sub(st.transStart).Seconds() / dur.Seconds())
			} else if !st.transStart.IsZero() {
				p = 0
			}
			if p >= 1 {
				st.transActive = false
			} else {
				u.needsAnimation = true
				return u.drawGreetingTransition(gtx, width, st, p, titleAlpha, titleOffset, statsAlpha, statsOffset)
			}
		}

		titleH := st.titleH
		statsH := st.statsH
		if titleH > 0 {
			area := clip.Rect(greetingClipRect(gtx, width, 0, titleH)).Push(gtx.Ops)
			u.drawGreetingTitleLayer(gtx, width, st.title, titleAlpha, titleOffset)
			area.Pop()
		}
		gap := 0
		if st.title != "" {
			gap = gtx.Dp(unit.Dp(greetingStatsGapDP))
		}
		statsY := titleH + gap
		if statsH > 0 {
			area := clip.Rect(greetingClipRect(gtx, width, statsY, statsH)).Push(gtx.Ops)
			u.drawGreetingStatsLayer(gtx, width, statsY, st.stats, statsAlpha, statsOffset)
			area.Pop()
		}
		totalY := statsY + statsH
		return layout.Dimensions{Size: image.Pt(width, totalY+gtx.Dp(unit.Dp(12)))}
	}
}

func (u *UI) drawGreetingTransition(gtx layout.Context, width int, st *greetingAnimState, p, titleAlpha float64, titleOffset int, statsAlpha float64, statsOffset int) layout.Dimensions {
	outA, inA, outRise, inRise := greetingTransitionSample(p, st.transReduced)
	heightT := smoothMotion01(p)
	titleH := lerpInt(st.fromTitleH, st.titleH, heightT)
	statsH := lerpInt(st.fromStatsH, st.statsH, heightT)

	fromHasTitle := st.fromTitle != ""
	toHasTitle := st.title != ""
	titlePresence := 1.0
	switch {
	case !fromHasTitle && !toHasTitle:
		titlePresence = 0
	case fromHasTitle != toHasTitle:
		if toHasTitle {
			titlePresence = heightT
		} else {
			titlePresence = 1 - heightT
		}
	}
	gap := int(math.Round(float64(gtx.Dp(unit.Dp(greetingStatsGapDP))) * titlePresence))
	rise := float64(gtx.Dp(unit.Dp(greetingTransitionRiseDP)))

	if titleH > 0 {
		area := clip.Rect(greetingClipRect(gtx, width, 0, titleH)).Push(gtx.Ops)
		if st.fromTitle != st.title {
			u.drawGreetingTitleLayer(gtx, width, st.fromTitle, outA*titleAlpha,
				titleOffset-int(math.Round(outRise*rise)))
			u.drawGreetingTitleLayer(gtx, width, st.title, inA*titleAlpha,
				titleOffset+int(math.Round(inRise*rise)))
		} else if st.title != "" {
			u.drawGreetingTitleLayer(gtx, width, st.title, titleAlpha, titleOffset)
		}
		area.Pop()
	}

	statsY := titleH + gap
	if statsH > 0 {
		area := clip.Rect(greetingClipRect(gtx, width, statsY, statsH)).Push(gtx.Ops)
		if st.fromStats != st.stats {
			u.drawGreetingStatsLayer(gtx, width, statsY, st.fromStats, outA*statsAlpha,
				statsOffset-int(math.Round(outRise*rise)))
			u.drawGreetingStatsLayer(gtx, width, statsY, st.stats, inA*statsAlpha,
				statsOffset+int(math.Round(inRise*rise)))
		} else if st.stats != "" {
			u.drawGreetingStatsLayer(gtx, width, statsY, st.stats, statsAlpha, statsOffset)
		}
		area.Pop()
	}
	totalY := statsY + statsH
	return layout.Dimensions{Size: image.Pt(width, totalY+gtx.Dp(unit.Dp(12)))}
}
