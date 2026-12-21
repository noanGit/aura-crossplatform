package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"math"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/f32"
	"gioui.org/io/event"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/text"
	"gioui.org/unit"
)

// drawNowPlayingBackdrop paints the Mac Now Playing background: a blurred copy
// of the current artwork over black, toned down by a top-to-bottom gradient.
func (u *UI) drawNowPlayingBackdrop(gtx layout.Context, snap appcore.Snapshot, W, H int) {
	paint.Fill(gtx.Ops, color.NRGBA{R: 0, G: 0, B: 0, A: 0xff})
	if snap.CurrentSong != nil {
		coverID := appcore.CoverIDForSong(*snap.CurrentSong)
		// Use the player bar's size first: it is already loaded, and blurred this
		// far a larger source looks the same while delaying the backdrop.
		path := u.coverPathCached(coverID, 72)
		if path == "" {
			path = u.coverPathCached(coverID, 340)
		}
		if path == "" {
			path = u.coverPathCached(coverID, 640)
		}
		if path == "" {
			path = u.core.CoverPath(coverID, 72)
		}
		if path != "" {
			if e := u.images.blurred(path); e != nil {
				stack := paint.PushOpacity(gtx.Ops, 0.55)
				func() {
					defer clip.Rect(image.Rect(0, 0, W, H)).Push(gtx.Ops).Pop()
					srcW := float32(maxInt(1, e.size.X))
					srcH := float32(maxInt(1, e.size.Y))
					scale := float32(W) / srcW
					if s := float32(H) / srcH; s > scale {
						scale = s
					}
					drawW := srcW * scale
					drawH := srcH * scale
					offX := int((float32(W) - drawW) / 2)
					offY := int((float32(H) - drawH) / 2)
					off := op.Offset(image.Pt(offX, offY)).Push(gtx.Ops)
					tr := op.Affine(f32.Affine2D{}.Scale(f32.Point{}, f32.Pt(scale, scale))).Push(gtx.Ops)
					e.op.Add(gtx.Ops)
					paint.PaintOp{}.Add(gtx.Ops)
					tr.Pop()
					off.Pop()
				}()
				stack.Pop()
			}
		}
	}
	g := paint.LinearGradientOp{
		Stop1:  f32.Pt(0, 0),
		Color1: color.NRGBA{R: 0, G: 0, B: 0, A: 0x59},
		Stop2:  f32.Pt(0, float32(H)),
		Color2: color.NRGBA{R: 0, G: 0, B: 0, A: 0xBF},
	}
	g.Add(gtx.Ops)
	paint.PaintOp{}.Add(gtx.Ops)
}

// drawNowPlaying mirrors the Mac Now Playing overlay: artwork and track text on
// the left, lyrics on the right, and a chevron-down close button top-right.
// Transport, progress and volume stay in the persistent player bar below.
func (u *UI) drawNowPlaying(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	prevLight := lightThemeActive
	applyThemePalette(false)
	defer applyThemePalette(prevLight)

	progress, offsetY := nowPlayingTransition(u.npAlpha, H)
	viewport := clip.Rect(image.Rect(0, 0, W, H)).Push(gtx.Ops)
	defer viewport.Pop()
	if offsetY != 0 {
		tr := op.Offset(image.Pt(0, offsetY)).Push(gtx.Ops)
		u.drawNowPlayingContent(gtx, snap, th, W, H, progress)
		tr.Pop()
		return
	}
	u.drawNowPlayingContent(gtx, snap, th, W, H, progress)
}

func nowPlayingTransition(alpha float32, height int) (opacity float32, offsetY int) {
	progress := float32(smoothMotion01(float64(alpha)))
	return progress, int(math.Round((1 - float64(progress)) * float64(height)))
}

func (u *UI) drawNowPlayingContent(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int, opacity float32) {
	withRect(gtx, image.Rect(0, 0, W, H), func(g layout.Context) layout.Dimensions {
		u.clickable(g, "np:blocker", func(g layout.Context) layout.Dimensions {
			return layout.Dimensions{Size: image.Pt(W, H)}
		}, nil)
		return layout.Dimensions{Size: image.Pt(W, H)}
	})
	var stack paint.OpacityStack
	pushed := opacity < 0.995
	if pushed {
		stack = paint.PushOpacity(gtx.Ops, opacity)
		defer stack.Pop()
	}
	u.drawNowPlayingBackdrop(gtx, snap, W, H)

	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	cover := int(math.Min(float64(W)*0.36, float64(H)*0.52))
	if cover < 1 {
		cover = 1
	}
	leftW := cover + dp(120)
	if leftW > W {
		leftW = W
	}
	leftRect := image.Rect(0, 0, leftW, H)
	rightRect := image.Rect(leftW, 0, W, H)
	withRect(gtx, leftRect, func(g layout.Context) layout.Dimensions {
		u.drawNowPlayingArtwork(g, snap, leftRect.Dx(), H, cover)
		return layout.Dimensions{Size: leftRect.Size()}
	})
	if rightRect.Dx() > 0 {
		withRect(gtx, rightRect, func(g layout.Context) layout.Dimensions {
			u.drawNowPlayingLyricsPane(g, snap, th, rightRect.Dx(), H)
			return layout.Dimensions{Size: rightRect.Size()}
		})
	}
	u.drawNowPlayingCloseButton(gtx, W, H)
}

// drawNowPlayingCloseButton mirrors the official top-trailing chevron-down
// circle, inset by the same amount from the top and trailing edges.
func (u *UI) drawNowPlayingCloseButton(gtx layout.Context, W, H int) {
	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	size := dp(30)
	inset := dp(22)
	x := W - inset - size
	y := inset
	if x < dp(8) {
		x = dp(8)
	}
	if y+size > H-dp(8) {
		y = H - dp(8) - size
	}
	if y < dp(8) {
		y = dp(8)
	}
	withRect(gtx, image.Rect(x, y, x+size, y+size), func(g layout.Context) layout.Dimensions {
		_, c := u.clickable(g, "np:close", func(ig layout.Context) layout.Dimensions {
			u.drawIconTintCentered(ig, image.Rect(0, 0, size, size), "close", 13, colTextDim)
			return layout.Dimensions{Size: image.Pt(size, size)}
		}, func(ig layout.Context, sz image.Point, c *clickArea) {
			fillRRect(ig, image.Rectangle{Max: sz}, sz.Y/2, surfaceA(lerpByte(0x14, 0x24, c.hoverT())))
		})
		if c.clicked {
			u.nowPlayingOpen = false
		}
		return layout.Dimensions{Size: image.Pt(size, size)}
	})
}

func drawArtworkShadow(gtx layout.Context, r image.Rectangle, radius, blur, dy int, opacity float32) {
	for i := 5; i >= 1; i-- {
		off := blur * i / 5
		rr := image.Rect(r.Min.X-off, r.Min.Y-off+dy, r.Max.X+off, r.Max.Y+off+dy)
		alpha := uint8(clamp01(float64(opacity)) * 120 / float64(i))
		fillRRect(gtx, rr, radius+off, color.NRGBA{R: 0, G: 0, B: 0, A: alpha})
	}
}

func (u *UI) measureTextExtent(gtx layout.Context, txt string, width int, opt textOptions) image.Point {
	if opt.size == 0 {
		opt.size = 14
	}
	if strings.TrimSpace(txt) == "" {
		return image.Pt(0, gtx.Sp(opt.size))
	}
	if width < 20 {
		width = 20
	}
	if u.textMetrics == nil {
		u.textMetrics = newLRU[textMeasureKey, image.Point](2048)
	}
	key := textMeasureKey{
		txt: txt, width: width, size: opt.size, heading: opt.heading, bold: opt.bold,
		align: opt.align, maxLines: opt.maxLines, truncate: opt.truncate,
		lineHeight: opt.lineHeight, lineScale: opt.lineScale, wrapWords: opt.wrapWords,
		metric: gtx.Metric,
	}
	if sz, ok := u.textMetrics.get(key); ok {
		return sz
	}
	u.measureOps.Reset()
	cg := gtx
	cg.Ops = &u.measureOps
	cg.Constraints = layout.Constraints{Min: image.Pt(0, 0), Max: image.Pt(width, 1<<20)}
	if opt.align == text.Middle {
		cg.Constraints.Min.X = width
	}
	d := u.drawText(cg, txt, opt)
	if d.Size.Y < gtx.Sp(opt.size) {
		d.Size.Y = gtx.Sp(opt.size)
	}
	u.textMetrics.put(key, d.Size)
	return d.Size
}

func (u *UI) rightClickArea(gtx layout.Context, key string, r image.Rectangle, fn func()) {
	c := u.clickState(key)
	c.update(gtx)
	if c.sawEvent {
		u.invalidateOnce = true
	}
	c.frame = u.frameID
	area := clip.Rect(image.Rectangle{Max: r.Size()}).Push(gtx.Ops)
	event.Op(gtx.Ops, c)
	area.Pop()
	if c.rightClicked {
		fn()
	}
}

func (u *UI) drawNowPlayingArtwork(gtx layout.Context, snap appcore.Snapshot, W, H, coverSize int) {
	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	song := snap.CurrentSong
	title := i18n.T("Nothing playing")
	artist := ""
	coverTitle, coverKey, coverID := appDisplayName, appDisplayName, ""
	if song != nil {
		title = song.Title
		if title == "" {
			title = i18n.T("Unknown title")
		}
		artist = song.Artist
		coverTitle = song.Album
		if coverTitle == "" {
			coverTitle = title
		}
		coverKey = song.AlbumID
		if coverKey == "" {
			coverKey = song.ID
		}
		coverID = appcore.CoverIDForSong(*song)
	}
	// Swift's auraDisplay applies Vavin's 1.30 optical scale to the nominal
	// 30 / 38 pt sizes, so draw the face at those effective sizes here.
	titleSize := 39
	artistSize := 14
	if coverSize > dp(460) {
		titleSize = 49
		artistSize = 17
	}
	titleOpt := textOptions{
		size: unit.Sp(titleSize), color: colText, heading: true,
		align: text.Middle, wrapWords: true, maxLines: 2, truncate: true,
	}
	titleSz := u.measureTextExtent(gtx, title, coverSize, titleOpt)
	artistOpt := textOptions{
		size: unit.Sp(artistSize), color: whiteA(0xB3),
		align: text.Middle, wrapWords: true,
	}
	var artistSz image.Point
	if artist != "" {
		artistSz = u.measureTextExtent(gtx, artist, coverSize, artistOpt)
	}
	gapCoverText := dp(26)
	textGap := dp(6)
	textBlockH := titleSz.Y
	if artist != "" {
		textBlockH += textGap + artistSz.Y
	}
	totalH := coverSize + gapCoverText + textBlockH
	startY := (H - totalH) / 2
	if startY < 0 {
		startY = 0
	}
	cx := (W - coverSize) / 2
	coverRect := image.Rect(cx, startY, cx+coverSize, startY+coverSize)
	withRect(gtx, coverRect, func(cg layout.Context) layout.Dimensions {
		drawArtworkShadow(cg, image.Rect(0, 0, coverSize, coverSize), dp(16), dp(30), dp(14), 0.5)
		u.drawCover(cg, coverTitle, coverKey, coverID, coverSize, dp(16))
		return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
	})
	if song != nil {
		withRect(gtx, coverRect, func(cg layout.Context) layout.Dimensions {
			u.rightClickArea(cg, "np:cover", image.Rectangle{Max: coverRect.Size()}, func() { u.openTrackMenu(*song) })
			return layout.Dimensions{Size: coverRect.Size()}
		})
	}
	y := startY + coverSize + gapCoverText
	withRect(gtx, image.Rect(cx, y, cx+coverSize, y+titleSz.Y), func(tg layout.Context) layout.Dimensions {
		tg.Constraints = layout.Constraints{Min: image.Pt(coverSize, 0), Max: image.Pt(coverSize, 1<<20)}
		return u.drawText(tg, title, titleOpt)
	})
	y += titleSz.Y
	if artist != "" {
		y += textGap
		withRect(gtx, image.Rect(cx, y, cx+coverSize, y+artistSz.Y), func(ag layout.Context) layout.Dimensions {
			ag.Constraints = layout.Constraints{Min: image.Pt(coverSize, 0), Max: image.Pt(coverSize, 1<<20)}
			return u.drawText(ag, artist, artistOpt)
		})
	}
	if song != nil {
		textRect := image.Rect(cx, startY+coverSize+gapCoverText, cx+coverSize, startY+coverSize+gapCoverText+textBlockH)
		withRect(gtx, textRect, func(tg layout.Context) layout.Dimensions {
			u.rightClickArea(tg, "np:text", image.Rectangle{Max: textRect.Size()}, func() { u.openTrackMenu(*song) })
			return layout.Dimensions{Size: textRect.Size()}
		})
	}
}

func (u *UI) drawNowPlayingLyricsPane(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	if snap.Lyrics.Loading {
		u.drawBouncingDotsCentered(gtx, W, H)
		return
	}
	if len(snap.Lyrics.Doc.Lines) == 0 {
		u.drawNowPlayingLyricsEmpty(gtx, snap, th, W, H)
		return
	}
	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	sheetW := minInt(W, dp(860))
	sheetX := (W - sheetW) / 2
	sheetRect := image.Rect(sheetX, 0, sheetX+sheetW, H)
	withRect(gtx, sheetRect, func(g layout.Context) layout.Dimensions {
		u.nowPlayingLyricsSheet(g, snap, th, "np:lyrics", sheetW, H)
		return layout.Dimensions{Size: image.Pt(sheetW, H)}
	})
	u.drawNowPlayingReload(gtx, th, W, H)
}

func (u *UI) drawBouncingDotsCentered(gtx layout.Context, W, H int) {
	u.needsAnimation = true
	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	dot := dp(11)
	spacing := dp(9)
	rise := dp(13)
	blockW := dot*3 + spacing*2
	blockH := dot + rise
	x0 := (W - blockW) / 2
	baseTop := (H-blockH)/2 + rise/2
	t := float64(gtx.Now.UnixNano()) / 1e9 / 0.9
	for i := 0; i < 3; i++ {
		phase := t - float64(i)/3.0
		lift := math.Max(0, math.Sin(phase*2*math.Pi))
		y := baseTop - int(lift*float64(rise))
		x := x0 + i*(dot+spacing)
		fillRRect(gtx, image.Rect(x, y, x+dot, y+dot), dot/2, whiteA(0x99))
	}
}

func (u *UI) drawNowPlayingLyricsEmpty(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	status := snap.Lyrics.Message
	if strings.TrimSpace(status) == "" {
		status = i18n.T("No lyrics for this song")
	} else {
		status = i18n.T(status)
	}
	iconSize := dp(26)
	maxTextW := W - dp(80)
	if maxTextW < 120 {
		maxTextW = 120
	}
	statusOpt := textOptions{size: 13, color: whiteA(0x8C), align: text.Middle, wrapWords: true, maxLines: 4}
	statusSz := u.measureTextExtent(gtx, status, maxTextW, statusOpt)
	retryLabel := i18n.T("Try again")
	retryOpt := textOptions{size: 12, color: th.accent}
	retrySz := u.measureTextExtent(gtx, retryLabel, maxTextW, retryOpt)
	gap := dp(8)
	btnH := retrySz.Y + dp(8)
	total := iconSize + gap + statusSz.Y + gap + dp(4) + btnH
	y := (H - total) / 2
	if y < 0 {
		y = 0
	}
	withRect(gtx, image.Rect((W-iconSize)/2, y, (W+iconSize)/2, y+iconSize), func(ig layout.Context) layout.Dimensions {
		drawQuoteBubble(ig, image.Rect(0, 0, iconSize, iconSize), whiteA(0x59))
		return layout.Dimensions{Size: image.Pt(iconSize, iconSize)}
	})
	y += iconSize + gap
	tx := (W - maxTextW) / 2
	withRect(gtx, image.Rect(tx, y, tx+maxTextW, y+statusSz.Y), func(tg layout.Context) layout.Dimensions {
		tg.Constraints = layout.Constraints{Min: image.Pt(maxTextW, 0), Max: image.Pt(maxTextW, 1<<20)}
		return u.drawText(tg, status, statusOpt)
	})
	y += statusSz.Y + gap + dp(4)
	btnW := retrySz.X + dp(16)
	bx := (W - btnW) / 2
	withRect(gtx, image.Rect(bx, y, bx+btnW, y+btnH), func(bg layout.Context) layout.Dimensions {
		_, c := u.clickable(bg, "np:lyrics:retry", func(ig layout.Context) layout.Dimensions {
			u.drawTextRow(ig, image.Rect(0, 0, btnW, btnH), retryLabel, textOptions{size: 12, color: th.accent, align: text.Middle})
			return layout.Dimensions{Size: image.Pt(btnW, btnH)}
		}, nil)
		if c.clicked {
			u.core.RefetchLyrics()
		}
		return layout.Dimensions{Size: image.Pt(btnW, btnH)}
	})
}

func drawQuoteBubble(gtx layout.Context, r image.Rectangle, c color.NRGBA) {
	x, y := float32(r.Min.X), float32(r.Min.Y)
	w, h := float32(r.Dx()), float32(r.Dy())
	if w <= 0 || h <= 0 {
		return
	}
	br := image.Rect(int(x+w*0.06), int(y+h*0.10), int(x+w*0.94), int(y+h*0.72))
	stroke := float32(maxInt(1, int(w/13)))
	strokeRRect(gtx, br, maxInt(2, int(w/10)), stroke, c)
	var p clip.Path
	p.Begin(gtx.Ops)
	p.MoveTo(f32.Pt(x+w*0.22, float32(br.Max.Y)))
	p.LineTo(f32.Pt(x+w*0.18, y+h*0.94))
	p.LineTo(f32.Pt(x+w*0.40, float32(br.Max.Y)))
	defer clip.Stroke{Path: p.End(), Width: stroke}.Op().Push(gtx.Ops).Pop()
	paint.Fill(gtx.Ops, c)
	// Two small quote marks inside the bubble.
	fillRRect(gtx, image.Rect(int(x+w*0.32), int(y+h*0.30), int(x+w*0.40), int(y+h*0.50)), maxInt(1, int(w/14)), c)
	fillRRect(gtx, image.Rect(int(x+w*0.53), int(y+h*0.30), int(x+w*0.61), int(y+h*0.50)), maxInt(1, int(w/14)), c)
}

func (u *UI) drawNowPlayingReload(gtx layout.Context, th uiTheme, W, H int) {
	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	label := i18n.T("Reload")
	textOpt := textOptions{size: 11, color: whiteA(0x99)}
	sz := u.measureTextExtent(gtx, label, W, textOpt)
	iconSize := dp(11)
	padH := dp(10)
	padV := dp(6)
	gap := dp(5)
	pillW := padH*2 + iconSize + gap + sz.X
	pillH := sz.Y + padV*2
	pad := dp(24)
	x := W - pad - pillW
	y := H - pad - pillH
	if x < 0 {
		x = 0
	}
	if y < 0 {
		y = 0
	}
	if pillW <= 0 || pillH <= 0 {
		return
	}
	t := u.clickState("np:reload").hoverT()
	bgA := lerpByte(0x1A, 0x2C, t)
	fg := whiteA(lerpByte(0x99, 0xCC, t))
	withRect(gtx, image.Rect(x, y, x+pillW, y+pillH), func(g layout.Context) layout.Dimensions {
		_, c := u.clickable(g, "np:reload", func(ig layout.Context) layout.Dimensions {
			icY := (pillH - iconSize) / 2
			drawRefreshIcon(ig, image.Rect(padH, icY, padH+iconSize, icY+iconSize), fg)
			tx := padH + iconSize + gap
			u.drawTextRow(ig, image.Rect(tx, 0, pillW-padH, pillH), label, textOptions{size: 11, color: fg})
			return layout.Dimensions{Size: image.Pt(pillW, pillH)}
		}, func(ig layout.Context, sz image.Point, c *clickArea) {
			fillRRect(ig, image.Rectangle{Max: sz}, sz.Y/2, whiteA(bgA))
		})
		if c.clicked {
			u.core.RefetchLyrics()
		}
		return layout.Dimensions{Size: image.Pt(pillW, pillH)}
	})
}

func drawRefreshIcon(gtx layout.Context, r image.Rectangle, c color.NRGBA) {
	cx := float32(r.Min.X+r.Max.X) / 2
	cy := float32(r.Min.Y+r.Max.Y) / 2
	rad := float32(minInt(r.Dx(), r.Dy())) * 0.36
	stroke := float32(maxInt(1, r.Dx()/8))
	start := -math.Pi * 0.35
	end := start + math.Pi*1.55
	var p clip.Path
	p.Begin(gtx.Ops)
	const steps = 18
	for i := 0; i <= steps; i++ {
		a := float32(start + (end-start)*float64(i)/steps)
		pt := f32.Pt(cx+rad*float32(math.Cos(float64(a))), cy+rad*float32(math.Sin(float64(a))))
		if i == 0 {
			p.MoveTo(pt)
		} else {
			p.LineTo(pt)
		}
	}
	func() {
		defer clip.Stroke{Path: p.End(), Width: stroke}.Op().Push(gtx.Ops).Pop()
		paint.Fill(gtx.Ops, c)
	}()
	ex := cx + rad*float32(math.Cos(float64(end)))
	ey := cy + rad*float32(math.Sin(float64(end)))
	head := float32(maxInt(2, r.Dx()/4))
	baseAng := float32(math.Atan2(math.Cos(float64(end)), -math.Sin(float64(end))))
	for _, sign := range []float32{-1, 1} {
		ang := baseAng + sign*0.65
		hx := ex - head*float32(math.Cos(float64(ang)))
		hy := ey - head*float32(math.Sin(float64(ang)))
		var hp clip.Path
		hp.Begin(gtx.Ops)
		hp.MoveTo(f32.Pt(ex, ey))
		hp.LineTo(f32.Pt(hx, hy))
		func() {
			defer clip.Stroke{Path: hp.End(), Width: stroke}.Op().Push(gtx.Ops).Pop()
			paint.Fill(gtx.Ops, c)
		}()
	}
}

func edgeFadeMask(y, H, fadeH float64) float32 {
	if fadeH <= 0 {
		return 1
	}
	var t float32
	if y < fadeH {
		t = float32(y / fadeH)
	} else if y > H-fadeH {
		t = float32((H - y) / fadeH)
	} else {
		return 1
	}
	if t < 0 {
		t = 0
	} else if t > 1 {
		t = 1
	}
	stops := [...]struct{ t, v float32 }{
		{0.00, 0.00},
		{0.25, 0.06},
		{0.50, 0.22},
		{0.75, 0.55},
		{1.00, 1.00},
	}
	for i := 1; i < len(stops); i++ {
		if t <= stops[i].t {
			span := stops[i].t - stops[i-1].t
			if span <= 0 {
				return stops[i].v
			}
			f := (t - stops[i-1].t) / span
			return stops[i-1].v + (stops[i].v-stops[i-1].v)*f
		}
	}
	return 1
}

func (u *UI) nowPlayingLyricsSheet(gtx layout.Context, snap appcore.Snapshot, th uiTheme, key string, W, H int) layout.Dimensions {
	doc := snap.Lyrics.Doc
	dpf := float64(gtx.Dp(unit.Dp(1)))
	paneDP := float64(H) / dpf
	lineSize := int(math.Round(math.Min(80, math.Max(48, paneDP*0.085))))
	spacing := gtx.Dp(unit.Dp(30))
	padX := gtx.Dp(unit.Dp(52))
	innerW := W - 2*padX
	if innerW < 60 {
		innerW = 60
	}
	topSpacer := int(float64(H) * 0.42)
	bottomSpacer := int(float64(H) * 0.55)
	synced := doc.Timed
	active := snap.LyricsActiveIndex
	if active < 0 {
		active = 0
	}
	if active >= len(doc.Lines) {
		active = len(doc.Lines) - 1
	}
	if !synced {
		active = -1
	}
	focus := active
	if focus < 0 {
		focus = 0
	}
	sig := fmt.Sprintf("%s|%s|%d", doc.Title, doc.Artist, len(doc.Lines))
	metricsKey := fmt.Sprintf("%s|%d|%d|%d|%s|%s", key, innerW, lineSize, spacing, snap.Lyrics.TrackKey, sig)
	lyrLayout := u.measureLyricLayout(gtx, doc, innerW, lineSize, spacing, metricsKey)
	heights := lyrLayout.heights

	browsing := false
	if synced {
		if ts, ok := u.lyricManual[key]; ok {
			if gtx.Now.Sub(ts) < 2*time.Second {
				browsing = true
			} else {
				delete(u.lyricManual, key)
			}
		}
	}
	st := u.lyricSync[key]
	prevBrowsing := st.browsing
	changed := st.sig != sig || st.width != innerW || st.active != active
	if changed {
		if st.sig == "" || st.sig != sig || st.width != innerW {
			st.prev = active
			if st.prev < 0 {
				st.prev = 0
			}
			if st.sig == "" {
				st.animStart = time.Time{}
			} else {
				st.animStart = gtx.Now
			}
		} else {
			prev := st.active
			if prev < 0 {
				prev = 0
			}
			st.prev = prev
			st.animStart = gtx.Now
		}
		st.active = active
		st.sig = sig
		st.width = innerW
	}
	st.browsing = browsing
	u.lyricSync[key] = st
	if synced && active >= 0 && !browsing && (changed || prevBrowsing) {
		center := topSpacer + lyrLayout.offsets[active] + heights[active]/2
		u.scrollRequests[key] = float32(center - H/2)
	}
	animT := float32(1)
	if !st.animStart.IsZero() {
		elapsed := gtx.Now.Sub(st.animStart).Seconds()
		if elapsed < 0.42 {
			u.needsAnimation = true
		}
		animT = clampF(float32(elapsed/0.42), 0, 1)
		animT = animT * animT * (3 - 2*animT)
	}
	prevFocus := st.prev
	if prevFocus < 0 || prevFocus >= len(doc.Lines) {
		prevFocus = focus
	}
	fadeH := gtx.Dp(unit.Dp(110))

	contentH := topSpacer + lyrLayout.offsets[len(heights)] + bottomSpacer
	return u.virtualScrollArea(gtx, key,
		func(contentW, viewportH int) int { return contentH },
		func(g layout.Context, off, contentW, viewportH int) {
			innerW := contentW - 2*padX
			if innerW < 60 {
				innerW = 60
			}
			start, end, y := lyricVisibleRangeLayout(lyrLayout, topSpacer, off, viewportH, virtualListBufferRows)
			for li := start; li < end; li++ {
				ln := doc.Lines[li]
				lh := heights[li]
				lineText := u.lyricDisplayText(doc, ln)
				if synced {
					targetOp := float32(0.8)
					if !browsing {
						targetOp = lyricOpacityAt(focus, li)
					}
					prevOp := float32(0.8)
					if !browsing && prevBrowsing {
						prevOp = 0.8
					} else if browsing && !prevBrowsing {
						prevOp = lyricOpacityAt(prevFocus, li)
					} else if !browsing {
						prevOp = lyricOpacityAt(prevFocus, li)
					}
					op := prevOp + (targetOp-prevOp)*animT
					targetScale := float32(1)
					if li != focus {
						targetScale = 0.66
					}
					prevScale := float32(1)
					if li != prevFocus {
						prevScale = 0.66
					}
					scale := prevScale + (targetScale-prevScale)*animT
					cyScreen := float64(y+lh/2) - float64(off)
					op *= edgeFadeMask(cyScreen, float64(viewportH), float64(fadeH))
					if op > 0.01 && strings.TrimSpace(lineText) != "" {
						alpha := uint8(clamp01(float64(op)) * 255)
						r := image.Rect(padX, y, padX+innerW, y+lh)
						withRect(g, r, func(lg layout.Context) layout.Dimensions {
							lw, lhh := innerW, lh
							drawLine := func(dg layout.Context) layout.Dimensions {
								return u.drawLyricLineScaled(dg, lineText, float32(lineSize), whiteA(alpha), scale, lw, lhh)
							}
							_, lc := u.clickable(lg, fmt.Sprintf("lyric:%s:%d", key, li), drawLine, nil)
							if lc.clicked {
								u.core.SeekSeconds(ln.Time + 0.01)
							}
							return layout.Dimensions{Size: image.Pt(lw, lhh)}
						})
					}
				} else {
					cyScreen := float64(y+lh/2) - float64(off)
					op := float32(0.8) * edgeFadeMask(cyScreen, float64(viewportH), float64(fadeH))
					if op > 0.01 && strings.TrimSpace(lineText) != "" {
						alpha := uint8(clamp01(float64(op)) * 255)
						r := image.Rect(padX, y, padX+innerW, y+lh)
						withRect(g, r, func(lg layout.Context) layout.Dimensions {
							u.drawTextRect(lg, image.Rect(0, 0, innerW, lh), lineText, textOptions{
								size: unit.Sp(lineSize), color: whiteA(alpha), bold: true, wrapWords: true,
							})
							return layout.Dimensions{Size: image.Pt(innerW, lh)}
						})
					}
				}
				y += lh + spacing
			}
		},
	)
}
