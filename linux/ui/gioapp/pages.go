package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/playback"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/f32"
	"gioui.org/io/pointer"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/text"
	"gioui.org/unit"
)

func formatDuration(seconds int) string {
	if seconds < 0 {
		seconds = 0
	}
	return fmt.Sprintf("%d:%02d", seconds/60, seconds%60)
}

func formatMillis(ms int64) string {
	if ms < 0 {
		ms = 0
	}
	return formatDuration(int(ms / 1000))
}

func gtxDp(g layout.Context, v float32) int {
	return int(float64(v) * float64(g.Metric.PxPerDp))
}

func (u *UI) uiScale() float32 {
	h := u.lastHeight
	if h <= 0 {
		h = 900
	}
	sc := float32(h) / 900
	if sc > 1 {
		sc = 1
	}
	if sc < 0.66 {
		sc = 0.66
	}
	return sc
}

func (u *UI) pageInset(gtx layout.Context, body layout.Widget) layout.Dimensions {
	return u.pageInsetTop(gtx, body, unit.Dp(92*u.uiScale()))
}

func (u *UI) pageInsetTop(gtx layout.Context, body layout.Widget, top unit.Dp) layout.Dimensions {
	return layout.Inset{Top: top, Left: unit.Dp(34), Right: unit.Dp(34), Bottom: unit.Dp(40)}.Layout(gtx, func(gtx layout.Context) layout.Dimensions {
		prev := u.layoutOriginY
		u.layoutOriginY += gtx.Dp(top)
		defer func() { u.layoutOriginY = prev }()
		return u.fullWidth(gtx, body)
	})
}

func (u *UI) fullWidth(gtx layout.Context, w layout.Widget) layout.Dimensions {
	if gtx.Constraints.Max.X > 0 {
		gtx.Constraints.Min.X = gtx.Constraints.Max.X
	}
	return w(gtx)
}

func (u *UI) vstack(gap int, children ...layout.Widget) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		if len(children) == 0 {
			return layout.Dimensions{Size: gtx.Constraints.Constrain(image.Pt(gtx.Constraints.Min.X, maxInt(gtx.Constraints.Min.Y, 0)))}
		}
		baseY := u.layoutOriginY
		cursor := 0
		remaining := gtx.Constraints.Max.Y
		crossMin := gtx.Constraints.Min.X
		crossMax := gtx.Constraints.Max.X
		maxW := crossMin
		maxBaseline := 0
		for i, child := range children {
			avail := remaining
			if avail < 0 {
				avail = 0
			}
			cgtx := gtx
			cgtx.Constraints = layout.Constraints{
				Min: image.Pt(crossMin, 0),
				Max: image.Pt(crossMax, avail),
			}
			if cgtx.Constraints.Max.X > 0 {
				cgtx.Constraints.Min.X = cgtx.Constraints.Max.X
			}
			prev := u.layoutOriginY
			u.layoutOriginY = baseY + cursor
			var d layout.Dimensions
			if cursor == 0 {
				d = child(cgtx)
			} else {
				tr := op.Offset(image.Pt(0, cursor)).Push(gtx.Ops)
				d = child(cgtx)
				tr.Pop()
			}
			u.layoutOriginY = prev
			if d.Size.X > maxW {
				maxW = d.Size.X
			}
			if b := d.Size.Y - d.Baseline; b > maxBaseline {
				maxBaseline = b
			}
			cursor += d.Size.Y
			if i < len(children)-1 {
				cursor += gap
			}
			remaining -= d.Size.Y
			if remaining < 0 {
				remaining = 0
			}
		}
		h := cursor
		if h < gtx.Constraints.Min.Y {
			h = gtx.Constraints.Min.Y
		}
		sz := gtx.Constraints.Constrain(image.Pt(maxW, h))
		return layout.Dimensions{Size: sz, Baseline: sz.Y - maxBaseline}
	}
}

func (u *UI) textWidget(txt string, opt textOptions) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		gtx.Constraints.Min.X = 0
		return u.drawText(gtx, txt, opt)
	}
}

func (u *UI) wrappedTextWidget(txt string, opt textOptions, maxWDP float32) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		gtx.Constraints.Min.X = 0
		gtx.Constraints.Min.Y = 0
		if maxWDP > 0 {
			maxW := gtx.Dp(unit.Dp(maxWDP))
			if gtx.Constraints.Max.X > maxW {
				gtx.Constraints.Max.X = maxW
			}
		}
		return u.drawText(gtx, txt, opt)
	}
}

func (u *UI) spacer(h int) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		return layout.Dimensions{Size: image.Pt(0, h)}
	}
}

func (u *UI) vspace(dp float32) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, gtx.Dp(unit.Dp(dp)))}
	}
}

// withBottomSpace adds invisible breathing room below a widget without changing its drawing.
func (u *UI) withBottomSpace(w layout.Widget, dp unit.Dp) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		d := w(gtx)
		extra := gtx.Dp(dp)
		return layout.Dimensions{Size: image.Pt(maxInt(d.Size.X, gtx.Constraints.Max.X), d.Size.Y+extra), Baseline: d.Baseline}
	}
}

func (u *UI) sectionTitle(txt string) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		return u.drawText(gtx, txt, textOptions{size: 52, color: colText, heading: true})
	}
}

func (u *UI) emptyMsg(txt string) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		gtx.Constraints.Min.X = 0
		gtx.Constraints.Max.X = minInt(gtx.Constraints.Max.X, gtx.Dp(unit.Dp(760)))
		return u.drawText(gtx, txt, textOptions{size: 16, color: colTextDim, wrapWords: true})
	}
}

func (u *UI) errorBanner(errText string, th uiTheme, retry func()) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		H := gtx.Dp(unit.Dp(66))
		gtx.Constraints.Min.X = W
		r := image.Rect(0, 0, W, H)
		fillRRect(gtx, r, 10, color.NRGBA{R: 0x3A, G: 0x16, B: 0x1C, A: 0xB8})
		strokeRRect(gtx, image.Rect(0, 0, W-1, H-1), 10, 1, color.NRGBA{R: 0xFF, G: 0x8A, B: 0x9A, A: 0x50})
		btnW := 0
		if retry != nil {
			btnW = gtx.Dp(unit.Dp(132))
		}
		u.drawTextRow(gtx, image.Rect(18, 0, W-btnW-18, H), i18n.Tf("Could not load: %s", errText), textOptions{size: 15, color: colText})
		if retry != nil {
			withRect(gtx, image.Rect(W-btnW-10, (H-gtx.Dp(unit.Dp(38)))/2, W-10, (H+gtx.Dp(unit.Dp(38)))/2), func(g layout.Context) layout.Dimensions {
				u.button(g, fmt.Sprintf("retry:%s", errText), buttonSpec{Label: i18n.T("Try again"), W: btnW, H: gtx.Dp(unit.Dp(38)), Flat: true}, th, retry)
				return layout.Dimensions{Size: image.Pt(btnW, gtx.Dp(unit.Dp(38)))}
			})
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) pageHeader(title, subtitle string) layout.Widget {
	return u.vstack(6,
		u.textWidget(title, textOptions{size: 80, color: colText, heading: true}),
		func() layout.Widget {
			if subtitle == "" {
				return u.spacer(0)
			}
			return u.wrappedTextWidget(subtitle, textOptions{size: 15, color: colTextDim, wrapWords: true}, 900)
		}(),
	)
}

// pageHeaderWithActions renders the standard page header and either places an
// action cluster at the top-right or stacks it below the title on narrow pages.
func (u *UI) pageHeaderWithActions(title, subtitle string, actionsWDP, actionsHDP float32, actions layout.Widget) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		gtx.Constraints.Min.X = W
		d := u.pageHeader(title, subtitle)(gtx)
		headH := d.Size.Y
		if actions == nil {
			return layout.Dimensions{Size: image.Pt(W, headH)}
		}
		actionsW := gtx.Dp(unit.Dp(actionsWDP))
		actionsH := gtx.Dp(unit.Dp(actionsHDP))
		if actionsW > W {
			actionsW = W
		}
		if W >= actionsW+gtx.Dp(unit.Dp(300)) {
			y := gtx.Dp(unit.Dp(22))
			if y+actionsH > headH {
				headH = y + actionsH
			}
			withRect(gtx, image.Rect(W-actionsW, y, W, y+actionsH), actions)
			return layout.Dimensions{Size: image.Pt(W, headH)}
		}
		y := headH + gtx.Dp(unit.Dp(8))
		withRect(gtx, image.Rect(0, y, actionsW, y+actionsH), actions)
		return layout.Dimensions{Size: image.Pt(W, y+actionsH)}
	}
}

func (u *UI) pagedHeader(gtx layout.Context, title, subtitle string, page, total int, key string, th uiTheme, onGo func(int)) layout.Dimensions {
	W := gtx.Constraints.Max.X
	gtx.Constraints.Min.X = W
	pagerW := gtx.Dp(unit.Dp(230))
	titleW := W - pagerW - gtx.Dp(unit.Dp(24))
	if titleW < gtx.Dp(unit.Dp(180)) {
		titleW = maxInt(gtx.Dp(unit.Dp(120)), W)
	}
	// Draw title and subtitle in flow using their real measured boxes; fixed-height
	// rects clipped Vavin's descenders (the "g" in Songs) and let them collide.
	td := u.drawTextFlow(gtx, 0, 0, titleW, title, textOptions{size: 80, color: colText, heading: true})
	y := td.Size.Y + gtx.Dp(unit.Dp(2))
	if subtitle != "" {
		sd := u.drawTextFlow(gtx, 0, y, titleW, subtitle, textOptions{size: 15, color: colTextDim, wrapWords: true})
		y += sd.Size.Y
	}
	pagerH := gtx.Dp(unit.Dp(38))
	withRect(gtx, image.Rect(W-pagerW, gtx.Dp(unit.Dp(20)), W, gtx.Dp(unit.Dp(20))+pagerH), func(g layout.Context) layout.Dimensions {
		u.pager(g, key, page, total, th, onGo)
		return layout.Dimensions{Size: image.Pt(pagerW, pagerH)}
	})
	if y < pagerH+gtx.Dp(unit.Dp(20)) {
		y = pagerH + gtx.Dp(unit.Dp(20))
	}
	return layout.Dimensions{Size: image.Pt(W, y)}
}

func (u *UI) pagedHeaderWidget(title, subtitle string, page, total int, key string, th uiTheme, onGo func(int)) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		return u.pagedHeader(gtx, title, subtitle, page, total, key, th, onGo)
	}
}

func (u *UI) shelfHeaderWidget(title, key string, th uiTheme, onRefresh func(), page, totalPages int, onPrev, onNext func()) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		H := gtx.Sp(62) + gtx.Dp(unit.Dp(8))
		gtx.Constraints.Min.X = W
		u.drawTextAt(gtx, 0, 0, title, textOptions{size: 52, color: colText, heading: true})
		bs := gtx.Dp(unit.Dp(30))
		gap := gtx.Dp(unit.Dp(4))
		top := gtx.Dp(unit.Dp(12))
		right := W
		place := func(k, icon string, enabled bool, onClick func()) {
			right -= bs
			x := right
			tint := colTextDim
			if !enabled {
				tint = colFaint
			}
			withRect(gtx, image.Rect(x, top, x+bs, top+bs), func(g layout.Context) layout.Dimensions {
				_, _ = u.button(g, k, buttonSpec{
					Icon: icon, IconSize: 15, W: bs, H: bs, Flat: true,
					Disabled: !enabled, HasIconTint: true, IconTint: tint,
				}, th, func() {
					if enabled && onClick != nil {
						onClick()
					}
				})
				return layout.Dimensions{Size: image.Pt(bs, bs)}
			})
			right -= gap
		}
		if onRefresh != nil {
			place(key+":refresh", "repeat", true, onRefresh)
		}
		if totalPages > 1 {
			place(key+":next", "chevron-right", onNext != nil, onNext)
			place(key+":prev", "chevron-left", onPrev != nil, onPrev)
			label := fmt.Sprintf("%d / %d", page+1, totalPages)
			tw := gtx.Dp(unit.Dp(46))
			right -= tw
			u.drawTextRow(gtx, image.Rect(right, top, right+tw, top+bs), label, textOptions{size: 12, color: colMuted, align: text.End})
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

// homeShelfPage returns the clamped current page for a home shelf.
func (u *UI) homeShelfPage(key string, total, perPage int) int {
	if u.homeShelfPages == nil {
		u.homeShelfPages = map[string]int{}
	}
	if perPage <= 0 {
		perPage = 1
	}
	totalPages := maxInt(1, (total+perPage-1)/perPage)
	p := u.homeShelfPages[key]
	if p < 0 {
		p = 0
	}
	if p >= totalPages {
		p = totalPages - 1
	}
	u.homeShelfPages[key] = p
	return p
}

// homeShelfNav builds the pager callbacks and header for a shelf.
func (u *UI) homeShelfHeader(title, key string, th uiTheme, onRefresh func(), total, perPage int) layout.Widget {
	page := u.homeShelfPage(key, total, perPage)
	totalPages := maxInt(1, (total+perPage-1)/perPage)
	var onPrev, onNext func()
	if page > 0 {
		page := page
		onPrev = func() { u.homeShelfPages[key] = page - 1 }
	}
	if page < totalPages-1 {
		page := page
		onNext = func() { u.homeShelfPages[key] = page + 1 }
	}
	return u.shelfHeaderWidget(title, key, th, onRefresh, page, totalPages, onPrev, onNext)
}

func songStarred(song subsonic.Song, snap appcore.Snapshot) bool {
	if v, ok := snap.FavOverrides[song.ID]; ok {
		return v && song.ID != ""
	}
	return song.Starred != "" && song.ID != ""
}

func (u *UI) favButton(gtx layout.Context, key string, song subsonic.Song, size int, th uiTheme, snap appcore.Snapshot) layout.Dimensions {
	W := gtx.Constraints.Max.X
	H := gtx.Constraints.Max.Y
	if W <= 0 || W > size+16 {
		W = size + 10
	}
	if H <= 0 || H > size+16 {
		H = size + 10
	}
	inbox := image.Pt(W, H)
	starred := songStarred(song, snap)
	_, c := u.clickable(gtx, key, func(g layout.Context) layout.Dimensions {
		tint := colTextDim
		if starred {
			tint = th.accent
		}
		if song.ID == "" {
			tint.A = 0x55
		}
		if starred {
			hr := image.Rect((inbox.X-size)/2, (inbox.Y-size)/2, (inbox.X+size)/2, (inbox.Y+size)/2)
			drawHeartFilled(g, hr, tint)
		} else {
			u.drawIconTintCentered(g, image.Rectangle{Max: inbox}, "heart", size, tint)
		}
		return layout.Dimensions{Size: inbox}
	}, func(g layout.Context, sz image.Point, c *clickArea) {
		fillHoverRRect(g, image.Rectangle{Max: sz}, minInt(sz.X, sz.Y)/2, hoverA(0x14), c.hoverT())
	})
	if c.clicked && song.ID != "" {
		u.core.ToggleFavorite(song)
	}
	return layout.Dimensions{Size: inbox}
}

func (u *UI) openTrackMenu(song subsonic.Song) {
	if song.ID == "" {
		return
	}
	u.trackMenuOpen = true
	u.trackMenuSong = song
	pos := image.Pt(int(u.rootPointer.pos.X), int(u.rootPointer.pos.Y))
	u.trackMenuPos = pos
	u.albumMenuOpen = false
	u.artistMenuOpen = false
	u.serverMenuOpen = false
	u.tunerOpen = false
	u.suggestHidden = true
	u.suggestions = nil
}

func trackColumns(gtx layout.Context, W int) (artistX, ratingX, timeX int) {
	return trackColumnsWithTrailing(gtx, W, 0)
}

func trackColumnsWithTrailing(gtx layout.Context, W, trailing int) (artistX, ratingX, timeX int) {
	timeW := gtx.Dp(unit.Dp(52))
	ratingW := gtx.Dp(unit.Dp(92))
	artistW := gtx.Dp(unit.Dp(200))
	timeX = W - trailing - timeW
	ratingX = timeX - ratingW
	artistX = ratingX - artistW
	if artistX < gtx.Dp(unit.Dp(250)) {
		artistX = maxInt(gtx.Dp(unit.Dp(220)), W*35/100)
		ratingX = artistX + maxInt(gtx.Dp(unit.Dp(110)), (timeX-artistX)*45/100)
		ratingX = minInt(ratingX, timeX-gtx.Dp(unit.Dp(70)))
	}
	return
}

func (u *UI) songList(gtx layout.Context, keyPrefix string, songs []subsonic.Song, th uiTheme, snap appcore.Snapshot, onPlay func(int)) layout.Dimensions {
	W := gtx.Constraints.Max.X
	if W <= 0 {
		W = gtx.Constraints.Min.X
	}
	rowH := gtx.Dp(unit.Dp(40))
	totalH := len(songs) * rowH
	for i, song := range songs {
		idx := i
		y := i * rowH
		r := image.Rect(0, y, W, y+rowH)
		withRect(gtx, r, func(rg layout.Context) layout.Dimensions {
			u.trackRow(rg, fmt.Sprintf("%s:%d", keyPrefix, idx), song, idx+1, th, snap, func() {
				if onPlay != nil {
					onPlay(idx)
				}
			})
			return layout.Dimensions{Size: r.Size()}
		})
	}
	return layout.Dimensions{Size: image.Pt(W, totalH)}
}

func trackPlayButtonSize(gtx layout.Context, rowH int) int {
	size := minInt(gtx.Dp(unit.Dp(27)), maxInt(18, rowH-gtx.Dp(unit.Dp(10))))
	if size < 18 {
		size = 18
	}
	return size
}

func coverPlayButtonSize(cover int) int {
	size := cover * 32 / 100
	if size < 28 {
		size = 28
	}
	if size > 46 {
		size = 46
	}
	return size
}

func playButtonIconSize(size int) int {
	switch {
	case size >= 42:
		return 18
	case size >= 32:
		return 16
	default:
		return 14
	}
}

func coverPlayButtonRect(r image.Rectangle, coverSize int) image.Rectangle {
	if r.Dx() <= 0 || r.Dy() <= 0 {
		return image.Rectangle{}
	}
	bs := coverPlayButtonSize(coverSize)
	if maxSize := minInt(r.Dx(), r.Dy()); bs > maxSize {
		bs = maxSize
	}
	x := r.Min.X + (r.Dx()-bs)/2
	y := r.Min.Y + (r.Dy()-bs)/2
	return image.Rect(x, y, x+bs, y+bs)
}

// circlePlayButton draws the shared round accent play action at rect. Its nested
// click state lets parent cards ignore the same click and keep their own action.
func (u *UI) circlePlayButton(gtx layout.Context, key string, rect image.Rectangle, th uiTheme, disabled bool, onClick func()) bool {
	return u.circlePlayButtonScaled(gtx, key, rect, th, disabled, 1, 1, onClick)
}

func (u *UI) circlePlayButtonScaled(gtx layout.Context, key string, rect image.Rectangle, th uiTheme, disabled bool, alpha, scale float32, onClick func()) bool {
	size := minInt(rect.Dx(), rect.Dy())
	if size <= 0 {
		return false
	}
	alpha = clampF(alpha, 0, 1)
	if alpha <= 0.001 {
		return false
	}
	if scale <= 0 {
		scale = 1
	}
	clicked := false
	withRect(gtx, image.Rect(rect.Min.X, rect.Min.Y, rect.Min.X+size, rect.Min.Y+size), func(g layout.Context) layout.Dimensions {
		var stack paint.OpacityStack
		opaque := alpha >= 0.999
		if !opaque {
			stack = paint.PushOpacity(g.Ops, alpha)
		}
		center := f32.Pt(float32(size)/2, float32(size)/2)
		tr := op.Affine(f32.Affine2D{}.Scale(center, f32.Pt(scale, scale))).Push(g.Ops)
		_, c := u.button(g, key, buttonSpec{
			Icon:     "play",
			IconSize: playButtonIconSize(size),
			W:        size,
			H:        size,
			Accent:   true,
			Round:    true,
			Disabled: disabled,
		}, th, onClick)
		if c.clicked {
			clicked = true
		}
		tr.Pop()
		if !opaque {
			stack.Pop()
		}
		return layout.Dimensions{Size: image.Pt(size, size)}
	})
	return clicked
}

// coverPlayOverlay draws the hover play button centered on a cover rectangle.
// hover is the eased cover hover progress, used to fade and gently scale the
// button in and out. It returns true when the nested button itself was clicked,
// so the parent card can suppress its navigation click.
func (u *UI) coverPlayOverlay(gtx layout.Context, key string, r image.Rectangle, coverSize int, th uiTheme, disabled bool, hover float32, onPlay func()) bool {
	if hover <= 0.001 || onPlay == nil {
		return false
	}
	rect := coverPlayButtonRect(r, coverSize)
	if rect.Empty() {
		return false
	}
	scale := 0.86 + 0.14*clampF(hover, 0, 1)
	return u.circlePlayButtonScaled(gtx, key, rect, th, disabled, hover, scale, onPlay)
}

type trackRowPlay struct {
	Key     string
	OnClick func()
}

func (u *UI) trackRow(rg layout.Context, key string, song subsonic.Song, number int, th uiTheme, snap appcore.Snapshot, onActivate func()) {
	u.trackRowEx(rg, key, song, number, th, snap, onActivate, false)
}

func (u *UI) trackRowEx(rg layout.Context, key string, song subsonic.Song, number int, th uiTheme, snap appcore.Snapshot, onActivate func(), showCover bool) {
	u.trackRowExWithPlay(rg, key, song, number, th, snap, onActivate, showCover, nil)
}

func (u *UI) trackRowExWithPlay(rg layout.Context, key string, song subsonic.Song, number int, th uiTheme, snap appcore.Snapshot, onActivate func(), showCover bool, play *trackRowPlay) {
	W := rg.Constraints.Max.X
	H := rg.Constraints.Max.Y
	current := snap.CurrentSong != nil && snap.CurrentSong.ID == song.ID
	downloaded := song.ID != "" && snap.DownloadedSongIDs[song.ID]
	trailing := 0
	playBtnSize := 0
	if play != nil {
		playBtnSize = trackPlayButtonSize(rg, H)
		trailing = playBtnSize + rg.Dp(unit.Dp(12))
	}
	artistX, ratingX, timeX := trackColumnsWithTrailing(rg, W, trailing)
	rating := song.UserRating
	if v, ok := snap.Ratings[song.ID]; ok {
		rating = v
	}
	nestedClick := false
	_, c := u.clickable(rg, key, func(g layout.Context) layout.Dimensions {
		hover := u.clickState(key).hoverT()

		// favourite heart, small and quiet before the track number
		heartBox := g.Dp(unit.Dp(20))
		withRect(g, image.Rect(0, (H-heartBox)/2, heartBox, (H+heartBox)/2), func(hg layout.Context) layout.Dimensions {
			u.favButton(hg, "fav:"+key, song, 14, th, snap)
			return layout.Dimensions{Size: image.Pt(heartBox, heartBox)}
		})
		if u.clickState("fav:" + key).clicked {
			nestedClick = true
		}
		numRect := image.Rect(g.Dp(unit.Dp(24)), 0, g.Dp(unit.Dp(54)), H)
		if showCover {
			coverSize := g.Dp(unit.Dp(27))
			cx := g.Dp(unit.Dp(24))
			if current {
				u.drawIconTintCentered(g, image.Rect(cx, 0, cx+coverSize, H), "volume", 13, th.accent)
			} else {
				withRect(g, image.Rect(cx, (H-coverSize)/2, cx+coverSize, (H+coverSize)/2), func(cg layout.Context) layout.Dimensions {
					title := song.Title
					if title == "" {
						title = i18n.T("Unknown title")
					}
					u.drawCover(cg, title, song.AlbumID, appcore.CoverIDForSong(song), coverSize, cg.Dp(unit.Dp(3)))
					return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
				})
			}
		} else if current {
			u.drawIconTintCentered(g, numRect, "volume", 12, th.accent)
		} else {
			u.drawTextRow(g, numRect, fmt.Sprintf("%d", number), textOptions{size: 13, color: colTextDim})
		}

		// title
		title := song.Title
		if title == "" {
			title = i18n.T("Unknown title")
		}
		titleColor := colText
		if current {
			titleColor = th.accent
		}
		titleX := g.Dp(unit.Dp(60))
		titleRight := artistX - g.Dp(unit.Dp(12))
		if titleRight < titleX+40 {
			titleRight = titleX + 40
		}
		u.drawTextRow(g, image.Rect(titleX, 0, titleRight, H), title, textOptions{size: 15, color: titleColor})

		// artist credits: each artist is a separate clickable link
		artistRect := image.Rect(artistX, 0, maxInt(artistX+40, ratingX-g.Dp(unit.Dp(8))), H)
		if artistRect.Dx() > 10 {
			if u.drawArtistLine(g, "track:"+key, u.songArtistRefs(song, snap), artistRect, 14, colTextDim, th.accent) {
				nestedClick = true
			}
		}
		// rating stars (five small stars; clicking sets/toggles)
		ratingRect := image.Rect(ratingX, 0, ratingX+g.Dp(unit.Dp(84)), H)
		if ratingRect.Dx() > 20 {
			withRect(g, ratingRect, func(rg2 layout.Context) layout.Dimensions {
				rw, rh := ratingRect.Dx(), ratingRect.Dy()
				starStep := rw / 5
				_, rc := u.clickable(rg2, "rating:"+key, func(sg layout.Context) layout.Dimensions {
					for s := 1; s <= 5; s++ {
						if s <= rating {
							drawStar(sg, image.Pt(starStep*(s-1)+starStep/2, rh/2), sg.Dp(unit.Dp(5)), th.accent)
						} else if hover > 0.001 {
							drawStar(sg, image.Pt(starStep*(s-1)+starStep/2, rh/2), sg.Dp(unit.Dp(5)), fadeAlpha(surfaceA(0x55), hover))
						}
					}
					return layout.Dimensions{Size: image.Pt(rw, rh)}
				}, nil)
				if rc.clicked {
					nestedClick = true
					idx := int(rc.clickPos.X)/maxInt(1, starStep) + 1
					if idx < 1 {
						idx = 1
					}
					if idx > 5 {
						idx = 5
					}
					newRating := idx
					if idx == rating {
						newRating = 0
					}
					u.core.SetSongRating(song, newRating)
				}
				return layout.Dimensions{Size: image.Pt(rw, rh)}
			})
		}

		// downloaded marker at the start of the duration column (never over rating stars)
		if downloaded {
			badge := image.Rect(timeX, 0, timeX+g.Dp(unit.Dp(16)), H)
			u.drawIconTintCentered(g, badge, "download", 13, th.accent)
		}

		// duration
		durationRight := W - trailing
		if durationRight < timeX {
			durationRight = W
		}
		u.drawTextRow(g, image.Rect(timeX, 0, durationRight, H), formatDuration(song.Duration), textOptions{size: 13, color: colTextDim, align: text.End})
		if play != nil && playBtnSize > 0 {
			margin := g.Dp(unit.Dp(6))
			btnRect := image.Rect(W-margin-playBtnSize, (H-playBtnSize)/2, W-margin, (H+playBtnSize)/2)
			if u.circlePlayButton(g, play.Key, btnRect, th, false, play.OnClick) {
				nestedClick = true
			}
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}, func(g layout.Context, sz image.Point, c *clickArea) {
		fillHoverRRect(g, image.Rectangle{Max: sz}, 6, hoverA(0x0C), c.hoverT())
		fillRect(g, image.Rect(0, sz.Y-1, sz.X, sz.Y), whiteA(0x08))
	})
	if c.rightClicked {
		u.openTrackMenu(song)
	}
	if c.clicked && !nestedClick && onActivate != nil {
		onActivate()
	}
}

// --- Grids and cards ---

func (u *UI) albumGrid(gtx layout.Context, keyPrefix string, albums []subsonic.Album, th uiTheme, snap appcore.Snapshot) layout.Dimensions {
	W := gtx.Constraints.Max.X
	if W <= 0 {
		W = 600
	}
	gap := gtx.Dp(unit.Dp(22))
	spec := coverSpecFor(snap.Cfg.CoverSize)
	minCover := gtx.Dp(unit.Dp(float32(spec.gridMin)))
	if minCover > W {
		minCover = maxInt(gtx.Dp(unit.Dp(100)), W)
	}
	cols := (W + gap) / (minCover + gap)
	if cols < 1 {
		cols = 1
	}
	cover := (W - gap*(cols-1)) / cols
	maxCover := gtx.Dp(unit.Dp(float32(spec.gridMax)))
	if cover > maxCover {
		cover = maxCover
		cols = maxInt(1, (W+gap)/(cover+gap))
	}
	textH := gtx.Dp(unit.Dp(54))
	cardH := cover + textH
	rows := (len(albums) + cols - 1) / cols
	totalH := rows*cardH + maxInt(0, rows-1)*gap
	startRow, endRow := u.cullItems(rows, 0, cardH+gap, virtualListBufferRows)
	for i := startRow * cols; i < len(albums) && i < endRow*cols; i++ {
		al := albums[i]
		idx := i
		x := (i % cols) * (cover + gap)
		y := (i / cols) * (cardH + gap)
		withRect(gtx, image.Rect(x, y, x+cover, y+cardH), func(cg layout.Context) layout.Dimensions {
			key := fmt.Sprintf("%s:album:%d:%s", keyPrefix, idx, al.ID)
			nestedArtist := false
			nestedPlay := false
			_, c := u.clickable(cg, key, func(g layout.Context) layout.Dimensions {
				hover := u.clickState(key).hoverT()
				coverRect := image.Rect(0, 0, cover, cover)
				shadowRRect(g, coverRect, gtx.Dp(unit.Dp(8)), gtx.Dp(unit.Dp(4)), 90)
				withRect(g, coverRect, func(gg layout.Context) layout.Dimensions {
					u.drawCoverState(gg, al.Name, al.ID, appcore.CoverIDForAlbum(al), cover, gtx.Dp(unit.Dp(8)), hover)
					return layout.Dimensions{Size: image.Pt(cover, cover)}
				})
				if u.coverPlayOverlay(g, key+":play", coverRect, cover, th, false, hover, func() {
					u.core.PlayAlbumByID(al.ID)
				}) {
					nestedPlay = true
				}
				title := al.Name
				if title == "" {
					title = i18n.T("Unknown album")
				}
				ty := cover + gtx.Dp(unit.Dp(7))
				u.drawTextRow(g, image.Rect(0, ty, cover, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(4))), title, textOptions{size: 15, color: colText})
				artistRect := image.Rect(0, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(5)), cover, cardH)
				if u.drawArtistLine(g, key+":artists", u.resolvedArtistRefs(al.Artist, al.ArtistID, al.Artists, snap), artistRect, 14, colTextDim, th.accent) {
					nestedArtist = true
				}
				return layout.Dimensions{Size: image.Pt(cover, cardH)}
			}, nil)
			if c.clicked && !nestedArtist && !nestedPlay {
				u.core.OpenAlbum(al)
			}
			if c.rightClicked {
				u.openAlbumMenu(al)
			}
			return layout.Dimensions{Size: image.Pt(cover, cardH)}
		})
	}
	return layout.Dimensions{Size: image.Pt(W, totalH)}
}

func (u *UI) artistGrid(gtx layout.Context, keyPrefix string, artists []subsonic.Artist, th uiTheme, snap appcore.Snapshot) layout.Dimensions {
	W := gtx.Constraints.Max.X
	if W <= 0 {
		W = 600
	}
	gap := gtx.Dp(unit.Dp(22))
	spec := coverSpecFor(snap.Cfg.CoverSize)
	minCover := gtx.Dp(unit.Dp(float32(spec.gridMin)))
	cols := (W + gap) / (minCover + gap)
	if cols < 1 {
		cols = 1
	}
	cover := (W - gap*(cols-1)) / cols
	maxCover := gtx.Dp(unit.Dp(float32(spec.gridMax)))
	if cover > maxCover {
		cover = maxCover
		cols = maxInt(1, (W+gap)/(cover+gap))
	}
	textH := gtx.Dp(unit.Dp(58))
	cardH := cover + textH
	rows := (len(artists) + cols - 1) / cols
	totalH := rows*cardH + maxInt(0, rows-1)*gap
	startRow, endRow := u.cullItems(rows, 0, cardH+gap, virtualListBufferRows)
	for i := startRow * cols; i < len(artists) && i < endRow*cols; i++ {
		ar := artists[i]
		idx := i
		x := (i % cols) * (cover + gap)
		y := (i / cols) * (cardH + gap)
		withRect(gtx, image.Rect(x, y, x+cover, y+cardH), func(cg layout.Context) layout.Dimensions {
			key := fmt.Sprintf("%s:artist:%d:%s", keyPrefix, idx, ar.ID)
			_, c := u.clickable(cg, key, func(g layout.Context) layout.Dimensions {
				shadowRRect(g, image.Rect(0, 0, cover, cover), cover/2, gtx.Dp(unit.Dp(3)), 80)
				withRect(g, image.Rect(0, 0, cover, cover), func(gg layout.Context) layout.Dimensions {
					u.drawCover(gg, ar.Name, ar.ID, ar.CoverArt, cover, cover/2)
					return layout.Dimensions{Size: image.Pt(cover, cover)}
				})
				name := ar.Name
				if name == "" {
					name = i18n.T("Unknown artist")
				}
				ty := cover + gtx.Dp(unit.Dp(9))
				u.drawTextCentered(g, image.Rect(0, ty, cover, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(4))), name, textOptions{size: 15, color: colText, align: text.Middle})
				u.drawTextCentered(g, image.Rect(0, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(5)), cover, cardH), i18n.NAlbums(ar.AlbumCount), textOptions{size: 14, color: colTextDim, align: text.Middle})
				return layout.Dimensions{Size: image.Pt(cover, cardH)}
			}, nil)
			if c.clicked {
				u.core.OpenArtist(ar)
			}
			if c.rightClicked {
				u.openArtistMenu(ar)
			}
			return layout.Dimensions{Size: image.Pt(cover, cardH)}
		})
	}
	return layout.Dimensions{Size: image.Pt(W, totalH)}
}

func (u *UI) recentFlow(gtx layout.Context, keyPrefix string, albums []subsonic.Album, th uiTheme, snap appcore.Snapshot) layout.Dimensions {
	W := gtx.Constraints.Max.X
	if W <= 0 {
		W = 600
	}
	cardW := gtx.Dp(unit.Dp(292))
	cardH := gtx.Dp(unit.Dp(92))
	gapX := gtx.Dp(unit.Dp(14))
	gapY := gtx.Dp(unit.Dp(12))
	cols := (W + gapX) / (cardW + gapX)
	if cols < 1 {
		cols = 1
	}
	rows := (len(albums) + cols - 1) / cols
	totalH := rows*cardH + maxInt(0, rows-1)*gapY
	startRow, endRow := u.cullItems(rows, 0, cardH+gapY, virtualListBufferRows)
	for i := startRow * cols; i < len(albums) && i < endRow*cols; i++ {
		al := albums[i]
		idx := i
		x := (i % cols) * (cardW + gapX)
		y := (i / cols) * (cardH + gapY)
		withRect(gtx, image.Rect(x, y, x+cardW, y+cardH), func(cg layout.Context) layout.Dimensions {
			cardKey := fmt.Sprintf("%s:recent:%d:%s", keyPrefix, idx, al.ID)
			nestedPlay := false
			_, c := u.clickable(cg, cardKey, func(g layout.Context) layout.Dimensions {
				hover := u.clickState(cardKey).hoverT()
				coverSize := gtxDp(g, 76)
				coverRect := image.Rect(8, 8, 8+coverSize, 8+coverSize)
				withRect(g, coverRect, func(gg layout.Context) layout.Dimensions {
					u.drawCoverState(gg, al.Name, al.ID, appcore.CoverIDForAlbum(al), coverSize, gtxDp(g, 10), hover)
					return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
				})
				if u.coverPlayOverlay(g, cardKey+":play", coverRect, coverSize, th, false, hover, func() {
					u.core.PlayAlbumByID(al.ID)
				}) {
					nestedPlay = true
				}
				title := al.Name
				if title == "" {
					title = i18n.T("Unknown album")
				}
				artist := al.Artist
				if artist == "" {
					artist = i18n.T("Unknown artist")
				}
				u.drawTextRow(g, image.Rect(8+coverSize+12, 22, cardW-12, 46), title, textOptions{size: 14, color: colText, bold: true})
				u.drawTextRow(g, image.Rect(8+coverSize+12, 46, cardW-12, 68), artist, textOptions{size: 12, color: colTextDim})
				return layout.Dimensions{Size: image.Pt(cardW, cardH)}
			}, func(g layout.Context, sz image.Point, c *clickArea) {
				top, bot := color.NRGBA{R: 0x22, G: 0x20, B: 0x29, A: 0xC8}, color.NRGBA{R: 0x15, G: 0x14, B: 0x1A, A: 0xD8}
				t := c.hoverT()
				top = hoverMix(top, colText, 0.08*t)
				bot = hoverMix(bot, colText, 0.05*t)
				gradientRRect(g, image.Rectangle{Max: sz}, 14, top, bot)
				strokeRRect(g, image.Rect(0, 0, sz.X-1, sz.Y-1), 14, 1, colGlassHi)
				strokeRRect(g, image.Rect(0, 0, sz.X-1, sz.Y-1), 14, 1, colGlassEdge)
			})
			if c.clicked && !nestedPlay {
				u.core.OpenAlbum(al)
			}
			if c.rightClicked {
				u.openAlbumMenu(al)
			}
			return layout.Dimensions{Size: image.Pt(cardW, cardH)}
		})
	}
	return layout.Dimensions{Size: image.Pt(W, totalH)}
}

// --- Page dispatch ---

// pagedTabParts is a tab whose header (title + pager) stays fixed while only
// the content below scrolls, following the Mac Aura layout where the title and
// controls live outside the scrolling list/grid.
type pagedTabParts struct {
	key     string
	header  layout.Widget
	content layout.Widget
}

func (u *UI) drawPagedTab(gtx layout.Context, snap appcore.Snapshot, th uiTheme, parts pagedTabParts) layout.Dimensions {
	return u.pageInset(gtx, func(gtx layout.Context) layout.Dimensions {
		if gtx.Constraints.Max.Y > 0 {
			gtx.Constraints.Min.Y = gtx.Constraints.Max.Y
		}
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		gtx.Constraints.Min.X = W
		gtx.Constraints.Max.X = W
		fullH := gtx.Constraints.Max.Y
		headerH := 0
		if parts.header != nil {
			headerH = parts.header(gtx).Size.Y
		}
		gap := gtx.Dp(unit.Dp(4))
		top := headerH + gap
		remH := fullH - top
		if fullH <= 0 || remH <= 1 {
			return layout.Dimensions{Size: image.Pt(W, maxInt(0, fullH))}
		}
		withRect(gtx, image.Rect(0, top, W, top+remH), func(g layout.Context) layout.Dimensions {
			g.Constraints = layout.Exact(image.Pt(W, remH))
			u.scrollArea(g, parts.key, parts.content)
			return layout.Dimensions{Size: image.Pt(W, remH)}
		})
		return layout.Dimensions{Size: image.Pt(W, fullH)}
	})
}

func (u *UI) drawPage(gtx layout.Context, snap appcore.Snapshot, th uiTheme, w, h int) {
	route := snap.Route.Name
	if route == "settings" {
		u.pageInset(gtx, func(gtx layout.Context) layout.Dimensions {
			if gtx.Constraints.Max.Y > 0 {
				gtx.Constraints.Min.Y = gtx.Constraints.Max.Y
			}
			return u.settingsBody(snap, th)(gtx)
		})
		return
	}
	switch route {
	case "songs":
		u.drawPagedTab(gtx, snap, th, u.songsTab(snap, th))
		return
	case "albums":
		u.drawPagedTab(gtx, snap, th, u.albumsTab(snap, th))
		return
	case "artists":
		u.drawPagedTab(gtx, snap, th, u.artistsTab(snap, th))
		return
	case "favorites":
		u.drawPagedTab(gtx, snap, th, u.favoritesTab(snap, th))
		return
	}
	key := "page:" + route
	switch route {
	case "detail":
		key += ":" + snap.Route.DetailKind + ":" + snap.Detail.ID
	case "search":
		key += ":" + snap.Search.Query
	case "made":
		if u.madeDetailVisible(snap) {
			key += ":" + u.selectedMixID
		}
	case "radar":
		if u.radarReleaseID != "" {
			key += ":" + u.radarReleaseID
		}
	}
	u.scrollArea(gtx, key, func(gtx layout.Context) layout.Dimensions {
		var body layout.Widget
		switch route {
		case "home":
			body = u.homeBody(snap, th)
		case "playlists":
			body = u.playlistsBody(snap, th)
		case "made":
			body = u.madeBody(snap, th)
		case "radar":
			body = u.radarBody(snap, th)
		case "wrapped":
			body = u.wrappedBody(snap, th)
		case "downloads":
			body = u.downloadsBody(snap, th)
		case "search":
			body = u.searchBody(snap, th)
		case "detail":
			body = u.detailBody(snap, th)
		case "placeholder":
			body = u.placeholderBody(snap, th)
		default:
			body = u.emptyMsg(i18n.T("Home"))
		}
		if route == "detail" {
			return u.pageInsetTop(gtx, body, unit.Dp(78*u.uiScale()))
		}
		return u.pageInset(gtx, body)
	})
}

func (u *UI) placeholderBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	title := snap.Route.Title
	subtitle := snap.Route.Subtitle
	msg := snap.Route.Message
	return u.vstack(16,
		u.pageHeader(title, subtitle),
		func(gtx layout.Context) layout.Dimensions {
			W := minInt(gtx.Constraints.Max.X, gtx.Dp(unit.Dp(520)))
			H := gtx.Dp(unit.Dp(88))
			gtx.Constraints.Min.X = W
			glassPanel(gtx, image.Rect(0, 0, W, H), 14)
			u.drawTextRect(gtx, image.Rect(18, 20, W-18, H-16), msg, textOptions{size: 14, color: colTextDim, wrapWords: true})
			return layout.Dimensions{Size: image.Pt(W, H)}
		},
	)
}

// --- Home ---

func (u *UI) homeQuickPicks(gtx layout.Context, keyPrefix string, albums []subsonic.Album, th uiTheme, snap appcore.Snapshot) layout.Dimensions {
	W := gtx.Constraints.Max.X
	if W <= 0 || len(albums) == 0 {
		return layout.Dimensions{}
	}
	cols := 3
	if W < gtx.Dp(unit.Dp(520)) {
		cols = 2
	}
	gap := gtx.Dp(unit.Dp(14))
	cardW := (W - gap*(cols-1)) / cols
	cardH := gtx.Dp(unit.Dp(70))
	rows := (len(albums) + cols - 1) / cols
	totalH := rows*cardH + maxInt(0, rows-1)*gap
	startRow, endRow := u.cullItems(rows, 0, cardH+gap, virtualListBufferRows)
	for i := startRow * cols; i < len(albums) && i < endRow*cols; i++ {
		al := albums[i]
		idx := i
		x := (i % cols) * (cardW + gap)
		y := (i / cols) * (cardH + gap)
		withRect(gtx, image.Rect(x, y, x+cardW, y+cardH), func(cg layout.Context) layout.Dimensions {
			quickKey := fmt.Sprintf("%s:quick:%d:%s", keyPrefix, idx, al.ID)
			nestedArtist := false
			nestedPlay := false
			_, c := u.clickable(cg, quickKey, func(g layout.Context) layout.Dimensions {
				hover := u.clickState(quickKey).hoverT()
				cover := gtxDp(g, 70)
				coverRect := image.Rect(0, 0, cover, cover)
				// Clip the whole tile to its rounded rect so the square cover inherits the corners.
				round := clip.UniformRRect(image.Rect(0, 0, cardW, cardH), gtx.Dp(unit.Dp(9)))
				area := round.Push(g.Ops)
				withRect(g, coverRect, func(gg layout.Context) layout.Dimensions {
					u.drawCoverState(gg, al.Name, al.ID, appcore.CoverIDForAlbum(al), cover, 0, hover)
					return layout.Dimensions{Size: image.Pt(cover, cover)}
				})
				if u.coverPlayOverlay(g, quickKey+":play", coverRect, cover, th, false, hover, func() {
					u.core.PlayAlbumByID(al.ID)
				}) {
					nestedPlay = true
				}
				title := al.Name
				if title == "" {
					title = i18n.T("Unknown album")
				}
				tx := cover + gtx.Dp(unit.Dp(14))
				u.drawTextRow(g, image.Rect(tx, cardH/2-gtx.Sp(15), cardW-gtx.Dp(unit.Dp(10)), cardH/2+gtx.Sp(1)), title, textOptions{size: 14, color: colText, bold: true})
				artistRect := image.Rect(tx, cardH/2+gtx.Sp(2), cardW-gtx.Dp(unit.Dp(10)), cardH/2+gtx.Sp(19))
				if u.drawArtistLine(g, quickKey+":artists", u.resolvedArtistRefs(al.Artist, al.ArtistID, al.Artists, snap), artistRect, 13, colTextDim, th.accent) {
					nestedArtist = true
				}
				area.Pop()
				return layout.Dimensions{Size: image.Pt(cardW, cardH)}
			}, func(g layout.Context, sz image.Point, c *clickArea) {
				a := lerpByte(0x12, 0x1E, c.hoverT())
				fillRRect(g, image.Rectangle{Max: sz}, gtx.Dp(unit.Dp(9)), hoverA(a))
			})
			if c.clicked && !nestedArtist && !nestedPlay {
				u.core.OpenAlbum(al)
			}
			return layout.Dimensions{Size: image.Pt(cardW, cardH)}
		})
	}
	return layout.Dimensions{Size: image.Pt(W, totalH)}
}

func (u *UI) horizontalList(key string, gap int) *layout.List {
	l := u.lists[key]
	if l == nil {
		l = &layout.List{Axis: layout.Horizontal, ScrollAnyAxis: true, Alignment: layout.Start, Gap: gap}
		u.lists[key] = l
	}
	return l
}

func (u *UI) homeShelfCard(gtx layout.Context, key string, album subsonic.Album, th uiTheme, snap appcore.Snapshot, coverSize int) {
	W := coverSize
	H := gtx.Constraints.Max.Y
	al := album
	nestedArtist := false
	nestedPlay := false
	_, c := u.clickable(gtx, key, func(g layout.Context) layout.Dimensions {
		hover := u.clickState(key).hoverT()
		cover := image.Rect(0, 0, coverSize, coverSize)
		shadowRRect(g, cover, gtx.Dp(unit.Dp(10)), gtx.Dp(unit.Dp(5)), 120)
		withRect(g, cover, func(cg layout.Context) layout.Dimensions {
			u.drawCoverState(cg, al.Name, al.ID, appcore.CoverIDForAlbum(al), coverSize, gtx.Dp(unit.Dp(10)), hover)
			return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
		})
		if u.coverPlayOverlay(g, key+":play", cover, coverSize, th, false, hover, func() {
			u.core.PlayAlbumByID(al.ID)
		}) {
			nestedPlay = true
		}
		title := al.Name
		if title == "" {
			title = i18n.T("Unknown album")
		}
		ty := coverSize + gtx.Dp(unit.Dp(9))
		u.drawTextRow(g, image.Rect(0, ty, W, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(4))), title, textOptions{size: 15, color: colText})
		artistRect := image.Rect(0, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(4))+gtx.Dp(unit.Dp(1)), W, H)
		refs := u.resolvedArtistRefs(al.Artist, al.ArtistID, al.Artists, snap)
		if u.drawArtistLine(g, key+":artists", refs, artistRect, 14, colTextDim, th.accent) {
			nestedArtist = true
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}, nil)
	if c.clicked && !nestedArtist && !nestedPlay {
		u.core.OpenAlbum(al)
	}
	if c.rightClicked {
		u.openAlbumMenu(al)
	}
}

func (u *UI) homeShelfWidget(title, keyPrefix string, albums []subsonic.Album, th uiTheme, snap appcore.Snapshot, showRefresh bool) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		gtx.Constraints.Min.X = W
		var onRefresh func()
		if showRefresh {
			onRefresh = func() { u.core.RefreshHome() }
		}
		spec := coverSpecFor(snap.Cfg.CoverSize)
		cover := gtx.Dp(unit.Dp(float32(spec.shelf)))
		gap := gtx.Dp(unit.Dp(22))
		perPage := maxInt(1, (W+gap)/(cover+gap))
		head := u.homeShelfHeader(title, keyPrefix, th, onRefresh, len(albums), perPage)
		hd := head(gtx)
		listH := cover + gtx.Dp(unit.Dp(78))
		if len(albums) == 0 {
			return hd
		}
		page := u.homeShelfPage(keyPrefix, len(albums), perPage)
		u.applyHomeAlbumWindow(keyPrefix, albums, page, perPage, cover)
		start := page * perPage
		end := minInt(len(albums), start+perPage)
		withRect(gtx, image.Rect(0, hd.Size.Y, W, hd.Size.Y+listH), func(g layout.Context) layout.Dimensions {
			cardH := listH - gtx.Dp(unit.Dp(8))
			for i := start; i < end; i++ {
				x := (i - start) * (cover + gap)
				al := albums[i]
				withRect(g, image.Rect(x, 0, x+cover, cardH), func(ig layout.Context) layout.Dimensions {
					u.homeShelfCard(ig, fmt.Sprintf("%s:card:%d:%s", keyPrefix, i, al.ID), al, th, snap, cover)
					return layout.Dimensions{Size: image.Pt(cover, cardH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(W, listH)}
		})
		return layout.Dimensions{Size: image.Pt(W, hd.Size.Y+listH+gtx.Dp(unit.Dp(26)))}
	}
}

func (u *UI) homeArtistShelfWidget(title, keyPrefix string, artists []subsonic.Artist, th uiTheme, snap appcore.Snapshot, showRefresh bool) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		gtx.Constraints.Min.X = W
		spec := coverSpecFor(snap.Cfg.CoverSize)
		cover := gtx.Dp(unit.Dp(float32(spec.shelf)))
		gap := gtx.Dp(unit.Dp(22))
		perPage := maxInt(1, (W+gap)/(cover+gap))
		var onRefresh func()
		if showRefresh {
			onRefresh = func() { u.core.RefreshHome() }
		}
		head := u.homeShelfHeader(title, keyPrefix, th, onRefresh, len(artists), perPage)
		hd := head(gtx)
		listH := cover + gtx.Dp(unit.Dp(78))
		if len(artists) == 0 {
			return hd
		}
		page := u.homeShelfPage(keyPrefix, len(artists), perPage)
		u.applyHomeArtistWindow(keyPrefix, artists, page, perPage, cover)
		start := page * perPage
		end := minInt(len(artists), start+perPage)
		withRect(gtx, image.Rect(0, hd.Size.Y, W, hd.Size.Y+listH), func(g layout.Context) layout.Dimensions {
			cardH := listH - gtx.Dp(unit.Dp(8))
			for i := start; i < end; i++ {
				x := (i - start) * (cover + gap)
				ar := artists[i]
				withRect(g, image.Rect(x, 0, x+cover, cardH), func(ig layout.Context) layout.Dimensions {
					_, c := u.clickable(ig, fmt.Sprintf("%s:card:%d:%s", keyPrefix, i, ar.ID), func(cg layout.Context) layout.Dimensions {
						shadowRRect(cg, image.Rect(0, 0, cover, cover), cover/2, gtx.Dp(unit.Dp(4)), 90)
						withRect(cg, image.Rect(0, 0, cover, cover), func(gg layout.Context) layout.Dimensions {
							u.drawCover(gg, ar.Name, ar.ID, ar.CoverArt, cover, cover/2)
							return layout.Dimensions{Size: image.Pt(cover, cover)}
						})
						name := ar.Name
						if name == "" {
							name = i18n.T("Unknown artist")
						}
						ty := cover + gtx.Dp(unit.Dp(9))
						u.drawTextCentered(cg, image.Rect(0, ty, cover, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(4))), name, textOptions{size: 15, color: colText, align: text.Middle})
						u.drawTextCentered(cg, image.Rect(0, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(5)), cover, cardH), i18n.NAlbums(ar.AlbumCount), textOptions{size: 14, color: colTextDim, align: text.Middle})
						return layout.Dimensions{Size: image.Pt(cover, cardH)}
					}, nil)
					if c.clicked {
						u.core.OpenArtist(ar)
					}
					if c.rightClicked {
						u.openArtistMenu(ar)
					}
					return layout.Dimensions{Size: image.Pt(cover, cardH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(W, listH)}
		})
		return layout.Dimensions{Size: image.Pt(W, hd.Size.Y+listH+gtx.Dp(unit.Dp(26)))}
	}
}

func (u *UI) homeSongShelfWidget(title, keyPrefix string, songs []subsonic.Song, th uiTheme, snap appcore.Snapshot, onPlay func(int), showRefresh bool) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		gtx.Constraints.Min.X = W
		spec := coverSpecFor(snap.Cfg.CoverSize)
		cover := gtx.Dp(unit.Dp(float32(spec.shelf)))
		gap := gtx.Dp(unit.Dp(22))
		perPage := maxInt(1, (W+gap)/(cover+gap))
		var onRefresh func()
		if showRefresh {
			onRefresh = func() { u.core.RefreshHome() }
		}
		head := u.homeShelfHeader(title, keyPrefix, th, onRefresh, len(songs), perPage)
		hd := head(gtx)
		listH := cover + gtx.Dp(unit.Dp(78))
		if len(songs) == 0 {
			return hd
		}
		page := u.homeShelfPage(keyPrefix, len(songs), perPage)
		u.applyHomeSongWindow(keyPrefix, songs, page, perPage, cover)
		start := page * perPage
		end := minInt(len(songs), start+perPage)
		withRect(gtx, image.Rect(0, hd.Size.Y, W, hd.Size.Y+listH), func(g layout.Context) layout.Dimensions {
			cardH := listH - gtx.Dp(unit.Dp(8))
			for i := start; i < end; i++ {
				x := (i - start) * (cover + gap)
				sg := songs[i]
				withRect(g, image.Rect(x, 0, x+cover, cardH), func(ig layout.Context) layout.Dimensions {
					cardKey := fmt.Sprintf("%s:card:%d:%s", keyPrefix, i, sg.ID)
					nestedArtist := false
					nestedPlay := false
					_, c := u.clickable(ig, cardKey, func(cg layout.Context) layout.Dimensions {
						hover := u.clickState(cardKey).hoverT()
						shadowRRect(cg, image.Rect(0, 0, cover, cover), gtx.Dp(unit.Dp(9)), gtx.Dp(unit.Dp(4)), 90)
						coverKey := sg.AlbumID
						if coverKey == "" {
							coverKey = sg.ID
						}
						coverRect := image.Rect(0, 0, cover, cover)
						withRect(cg, coverRect, func(gg layout.Context) layout.Dimensions {
							u.drawCoverState(gg, sg.Title, coverKey, appcore.CoverIDForSong(sg), cover, gtx.Dp(unit.Dp(9)), hover)
							return layout.Dimensions{Size: image.Pt(cover, cover)}
						})
						if u.coverPlayOverlay(cg, cardKey+":play", coverRect, cover, th, sg.ID == "", hover, func() {
							u.core.PlayList(songs, i, false)
						}) {
							nestedPlay = true
						}
						title := sg.Title
						if title == "" {
							title = i18n.T("Unknown title")
						}
						ty := cover + gtx.Dp(unit.Dp(9))
						u.drawTextRow(cg, image.Rect(0, ty, cover, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(4))), title, textOptions{size: 15, color: colText, maxLines: 1, truncate: true})
						artistRect := image.Rect(0, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(5)), cover, cardH)
						if u.drawArtistLine(cg, cardKey+":artists", u.songArtistRefs(sg, snap), artistRect, 14, colTextDim, th.accent) {
							nestedArtist = true
						}
						return layout.Dimensions{Size: image.Pt(cover, cardH)}
					}, nil)
					if c.clicked && !nestedArtist && !nestedPlay && onPlay != nil {
						onPlay(i)
					}
					if c.rightClicked {
						u.openTrackMenu(sg)
					}
					return layout.Dimensions{Size: image.Pt(cover, cardH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(W, listH)}
		})
		return layout.Dimensions{Size: image.Pt(W, hd.Size.Y+listH+gtx.Dp(unit.Dp(26)))}
	}
}

func (u *UI) homeWrappedCard(snap appcore.Snapshot, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(86))
		year := snap.Wrapped.Year
		if year == 0 {
			year = time.Now().Year()
		}
		withRect(gtx, image.Rect(0, 0, W, H), func(cg layout.Context) layout.Dimensions {
			_, c := u.clickable(cg, "home:wrapped-card", func(g layout.Context) layout.Dimensions {
				cover := gtxDp(g, 64)
				withRect(g, image.Rect(14, (H-cover)/2, 14+cover, (H+cover)/2), func(gg layout.Context) layout.Dimensions {
					radius := 10
					if e := u.images.embeddedAsset("appicon/aura_256.png"); e != nil {
						u.paintCoverImage(gg, e, image.Rect(0, 0, cover, cover), radius, cover)
					} else {
						top, bot := coverColors("wrapped")
						gradientRRect(gg, image.Rect(0, 0, cover, cover), radius, top, bot)
					}
					return layout.Dimensions{Size: image.Pt(cover, cover)}
				})
				u.drawTextRow(g, image.Rect(14+cover+16, 20, W-58, 48), i18n.Tf("Your %d Wrapped", year), textOptions{size: 18, color: colText, bold: true})
				u.drawTextRow(g, image.Rect(14+cover+16, 48, W-58, 72), i18n.T("Your top songs, artists & genres"), textOptions{size: 13, color: colTextDim})
				u.drawIconTintAt(g, W-gtxDp(g, 34), (H-15)/2, "chevron-right", 15, colTextDim)
				return layout.Dimensions{Size: image.Pt(W, H)}
			}, func(g layout.Context, sz image.Point, c *clickArea) {
				glassPanel(g, image.Rectangle{Max: sz}, 14)
				fillHoverRRect(g, image.Rectangle{Max: sz}, 14, hoverA(0x0A), c.hoverT())
			})
			if c.clicked {
				u.core.SelectRoute("wrapped")
			}
			return layout.Dimensions{Size: image.Pt(W, H)}
		})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) homeSectionWidget(id string, snap appcore.Snapshot, th uiTheme) layout.Widget {
	switch id {
	case "favoriteArtists":
		artists := snap.LibraryStarred.Artists
		if len(artists) == 0 {
			return nil
		}
		return u.homeArtistShelfWidget(i18n.T("Favorite Artists"), "home:favArtists", artists, th, snap, true)
	case "favoriteSongs":
		songs := snap.LibraryStarred.Songs
		if len(songs) == 0 {
			return nil
		}
		return u.homeSongShelfWidget(i18n.T("Favorite Songs"), "home:favSongs", songs, th, snap, func(i int) {
			u.openSongAlbum(songs[i])
		}, true)
	case "recentlyAdded":
		if len(snap.Home.Newest) == 0 {
			return nil
		}
		return u.homeShelfWidget(i18n.T("Recently added"), "home:newest", snap.Home.Newest, th, snap, true)
	case "recentlyPlayed":
		if len(snap.Home.Recent) == 0 {
			return nil
		}
		return u.homeShelfWidget(i18n.T("Recently played"), "home:recent", snap.Home.Recent, th, snap, true)
	case "frequentlyPlayed":
		if len(snap.Home.Frequent) == 0 {
			return nil
		}
		return u.homeShelfWidget(i18n.T("Frequently played"), "home:freq", snap.Home.Frequent, th, snap, true)
	case "randomAlbums":
		if len(snap.Home.Random) == 0 {
			return nil
		}
		return u.homeShelfWidget(i18n.T("Random Albums"), "home:random", snap.Home.Random, th, snap, true)
	}
	return nil
}

func (u *UI) homeBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg
	emptyHome := len(snap.Home.Newest) == 0 && len(snap.Home.Recent) == 0 && len(snap.Home.Frequent) == 0 && len(snap.Home.Random) == 0
	if !snap.Home.Loaded || (snap.Home.Loading && emptyHome) {
		if snap.Home.Error != "" && !snap.Home.Loading {
			return u.vstack(0,
				u.withBottomSpace(u.homeGreetingWidget(snap), 22),
				u.errorBanner(snap.Home.Error, th, func() { u.core.LoadHome() }),
			)
		}
		return u.vstack(0,
			u.withBottomSpace(u.homeGreetingWidget(snap), 22),
			u.emptyMsg(i18n.T("Loading recently added albums...")),
		)
	}
	children := []layout.Widget{
		u.withBottomSpace(u.homeGreetingWidget(snap), 22),
	}
	if snap.Home.Error != "" {
		children = append(children, u.withBottomSpace(u.errorBanner(snap.Home.Error, th, func() { u.core.LoadHome() }), 20))
	}
	if cfg.WrappedShowOnHome {
		children = append(children, u.withBottomSpace(u.homeWrappedCard(snap, th), 22))
	}
	recentCards := snap.Home.Recent
	if len(recentCards) == 0 {
		recentCards = snap.Home.Newest
	}
	if len(recentCards) > 6 {
		recentCards = recentCards[:6]
	}
	if len(recentCards) > 0 {
		children = append(children, u.withBottomSpace(func(gtx layout.Context) layout.Dimensions {
			return u.homeQuickPicks(gtx, "home", recentCards, th, snap)
		}, 34))
	}
	order := cfg.HomeSectionOrder
	if len(order) == 0 {
		order = []string{"favoriteArtists", "favoriteSongs", "recentlyAdded", "recentlyPlayed", "frequentlyPlayed", "randomAlbums"}
	}
	added := 0
	for _, id := range order {
		if w := u.homeSectionWidget(id, snap, th); w != nil {
			children = append(children, w)
			added++
		}
	}
	if len(recentCards) == 0 && added == 0 && !cfg.WrappedShowOnHome {
		children = append(children, u.emptyMsg(i18n.T("No albums found yet. Scan your library and they will show up here.")))
	}
	return u.vstack(0, children...)
}

// --- Songs / Albums / Artists ---

func (u *UI) songsTab(snap appcore.Snapshot, th uiTheme) pagedTabParts {
	if !snap.SongsLoaded && snap.PrefetchStarted {
		return pagedTabParts{
			key:     "page:songs:loading",
			header:  u.pageHeader(i18n.T("Songs"), i18n.T("Loading songs...")),
			content: u.spacer(0),
		}
	}
	all := snap.LibrarySongs
	totalPages := (len(all) + appcore.SongsPageSize - 1) / appcore.SongsPageSize
	if totalPages < 1 {
		totalPages = 1
	}
	if u.pageSongs < 1 {
		u.pageSongs = 1
	} else if u.pageSongs > totalPages {
		u.pageSongs = totalPages
	}
	cur := u.pageSongs
	start := (cur - 1) * appcore.SongsPageSize
	end := start + appcore.SongsPageSize
	if end > len(all) {
		end = len(all)
	}
	var slice []subsonic.Song
	if start < len(all) {
		slice = all[start:end]
	}
	subtitle := i18n.NSongs(len(all))
	tbl := u.emptyMsg(i18n.T("No songs on this page."))
	if len(all) == 0 {
		tbl = u.emptyMsg(i18n.T("No songs found."))
	} else if len(slice) > 0 {
		tbl = u.songTableWidget(fmt.Sprintf("songs:%d", cur), slice, false, th, snap, func(idx int) {
			u.core.PlayList(slice, idx, false)
		})
	}
	return pagedTabParts{
		key:     fmt.Sprintf("page:songs:%d", cur),
		header:  u.pagedHeaderWidget(i18n.T("Songs"), subtitle, cur, totalPages, "songs", th, func(p int) { u.pageSongs = p }),
		content: tbl,
	}
}

func (u *UI) albumsTab(snap appcore.Snapshot, th uiTheme) pagedTabParts {
	if !snap.AlbumsLoaded && snap.PrefetchStarted {
		return pagedTabParts{
			key:     "page:albums:loading",
			header:  u.pageHeader(i18n.T("Albums"), i18n.T("Loading albums...")),
			content: u.spacer(0),
		}
	}
	all := snap.LibraryAlbums
	totalPages := (len(all) + appcore.AlbumsPageSize - 1) / appcore.AlbumsPageSize
	if totalPages < 1 {
		totalPages = 1
	}
	if u.pageAlbums < 1 {
		u.pageAlbums = 1
	} else if u.pageAlbums > totalPages {
		u.pageAlbums = totalPages
	}
	cur := u.pageAlbums
	start := (cur - 1) * appcore.AlbumsPageSize
	end := start + appcore.AlbumsPageSize
	if end > len(all) {
		end = len(all)
	}
	var slice []subsonic.Album
	if start < len(all) {
		slice = all[start:end]
	}
	var grid layout.Widget
	if len(slice) == 0 {
		grid = u.emptyMsg(i18n.T("No albums found yet. Scan your library and they will show up here."))
	} else {
		grid = func(gtx layout.Context) layout.Dimensions {
			return u.albumGrid(gtx, fmt.Sprintf("albums:%d", cur), slice, th, snap)
		}
	}
	return pagedTabParts{
		key:     fmt.Sprintf("page:albums:%d", cur),
		header:  u.pagedHeaderWidget(i18n.T("Albums"), i18n.NAlbums(len(all)), cur, totalPages, "albums", th, func(p int) { u.pageAlbums = p }),
		content: grid,
	}
}

func (u *UI) artistsTab(snap appcore.Snapshot, th uiTheme) pagedTabParts {
	if !snap.ArtistsLoaded && snap.PrefetchStarted {
		return pagedTabParts{
			key:     "page:artists:loading",
			header:  u.pageHeader(i18n.T("Artists"), i18n.T("Loading artists...")),
			content: u.spacer(0),
		}
	}
	all := snap.LibraryArtists
	totalPages := (len(all) + appcore.ArtistsPageSize - 1) / appcore.ArtistsPageSize
	if totalPages < 1 {
		totalPages = 1
	}
	if u.pageArtists < 1 {
		u.pageArtists = 1
	} else if u.pageArtists > totalPages {
		u.pageArtists = totalPages
	}
	cur := u.pageArtists
	start := (cur - 1) * appcore.ArtistsPageSize
	end := start + appcore.ArtistsPageSize
	if end > len(all) {
		end = len(all)
	}
	var slice []subsonic.Artist
	if start < len(all) {
		slice = all[start:end]
	}
	var grid layout.Widget
	if len(slice) == 0 {
		grid = u.emptyMsg(i18n.T("No artists found."))
	} else {
		grid = func(gtx layout.Context) layout.Dimensions {
			return u.artistGrid(gtx, fmt.Sprintf("artists:%d", cur), slice, th, snap)
		}
	}
	return pagedTabParts{
		key:     fmt.Sprintf("page:artists:%d", cur),
		header:  u.pagedHeaderWidget(i18n.T("Artists"), "", cur, totalPages, "artists", th, func(p int) { u.pageArtists = p }),
		content: grid,
	}
}

func (u *UI) favoritesTab(snap appcore.Snapshot, th uiTheme) pagedTabParts {
	if !snap.FavoritesLoaded && snap.PrefetchStarted {
		return pagedTabParts{
			key:     "page:favorites:loading",
			header:  u.pageHeader(i18n.T("Favorites"), i18n.T("Loading favorites...")),
			content: u.spacer(0),
		}
	}
	starred := snap.LibraryStarred
	totalItems := len(starred.Artists) + len(starred.Albums) + len(starred.Songs)
	totalPages := (totalItems + appcore.FavoritesPageSize - 1) / appcore.FavoritesPageSize
	if totalPages < 1 {
		totalPages = 1
	}
	if u.pageFavorites < 1 {
		u.pageFavorites = 1
	} else if u.pageFavorites > totalPages {
		u.pageFavorites = totalPages
	}
	cur := u.pageFavorites
	startIdx := (cur - 1) * appcore.FavoritesPageSize
	endIdx := startIdx + appcore.FavoritesPageSize
	if endIdx > totalItems {
		endIdx = totalItems
	}
	var pageArtists []subsonic.Artist
	var pageAlbums []subsonic.Album
	var pageSongs []subsonic.Song
	idx := 0
	for _, artist := range starred.Artists {
		if idx >= startIdx && idx < endIdx {
			pageArtists = append(pageArtists, artist)
		}
		idx++
	}
	for _, album := range starred.Albums {
		if idx >= startIdx && idx < endIdx {
			pageAlbums = append(pageAlbums, album)
		}
		idx++
	}
	for _, song := range starred.Songs {
		if idx >= startIdx && idx < endIdx {
			pageSongs = append(pageSongs, song)
		}
		idx++
	}
	header := u.pagedHeaderWidget(i18n.T("Favorites"), "", cur, totalPages, "favorites", th, func(p int) { u.pageFavorites = p })
	key := fmt.Sprintf("page:favorites:%d", cur)
	if totalItems == 0 {
		return pagedTabParts{key: key, header: header, content: u.emptyMsg(i18n.T("No favorites yet."))}
	}
	children := make([]layout.Widget, 0, 6)
	if len(pageArtists) > 0 {
		children = append(children, u.sectionTitle(i18n.T("Artists")))
		artists := pageArtists
		children = append(children, func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			rowH := gtx.Dp(unit.Dp(36))
			startIdx, endIdx := u.cullItems(len(artists), 0, rowH, virtualListBufferRows)
			for i := startIdx; i < endIdx; i++ {
				ar := artists[i]
				y := i * rowH
				withRect(gtx, image.Rect(0, y, W, y+rowH), func(rg layout.Context) layout.Dimensions {
					_, c := u.clickable(rg, fmt.Sprintf("fav-artist:%d:%s", i, ar.ID), func(g layout.Context) layout.Dimensions {
						name := ar.Name
						if name == "" {
							name = i18n.T("Unknown artist")
						}
						u.drawTextRow(g, image.Rect(8, 0, W-8, rowH), name, textOptions{size: 14, color: colText})
						return layout.Dimensions{Size: image.Pt(W, rowH)}
					}, func(g layout.Context, sz image.Point, c *clickArea) {
						fillHoverRRect(g, image.Rectangle{Max: sz}, 8, hoverA(0x0A), c.hoverT())
					})
					if c.clicked {
						u.core.OpenArtist(ar)
					}
					if c.rightClicked {
						u.openArtistMenu(ar)
					}
					return layout.Dimensions{Size: image.Pt(W, rowH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(W, len(artists)*rowH)}
		})
	}
	if len(pageAlbums) > 0 {
		children = append(children, u.sectionTitle(i18n.T("Albums")), func(gtx layout.Context) layout.Dimensions {
			return u.albumGrid(gtx, "fav-albums", pageAlbums, th, snap)
		})
	}
	if len(pageSongs) > 0 {
		children = append(children, u.sectionTitle(i18n.T("Songs")), u.songTableWidget(fmt.Sprintf("fav-songs:%d", cur), pageSongs, false, th, snap, func(i int) {
			u.core.PlayList(pageSongs, i, false)
		}))
	}
	return pagedTabParts{key: key, header: header, content: u.vstack(10, children...)}
}

func (u *UI) playlistGrid(gtx layout.Context, keyPrefix string, playlists []subsonic.Playlist, th uiTheme, snap appcore.Snapshot) layout.Dimensions {
	W := gtx.Constraints.Max.X
	if W <= 0 {
		W = 600
	}
	gap := gtx.Dp(unit.Dp(22))
	spec := coverSpecFor(snap.Cfg.CoverSize)
	minCover := gtx.Dp(unit.Dp(float32(spec.gridMin)))
	cols := (W + gap) / (minCover + gap)
	if cols < 1 {
		cols = 1
	}
	cover := (W - gap*(cols-1)) / cols
	maxCover := gtx.Dp(unit.Dp(float32(spec.gridMax)))
	if cover > maxCover {
		cover = maxCover
		cols = maxInt(1, (W+gap)/(cover+gap))
	}
	textH := gtx.Dp(unit.Dp(54))
	cardH := cover + textH
	rows := (len(playlists) + cols - 1) / cols
	totalH := rows*cardH + maxInt(0, rows-1)*gap
	startRow, endRow := u.cullItems(rows, 0, cardH+gap, virtualListBufferRows)
	for i := startRow * cols; i < len(playlists) && i < endRow*cols; i++ {
		pl := playlists[i]
		idx := i
		x := (i % cols) * (cover + gap)
		y := (i / cols) * (cardH + gap)
		withRect(gtx, image.Rect(x, y, x+cover, y+cardH), func(cg layout.Context) layout.Dimensions {
			cardKey := fmt.Sprintf("%s:playlist:%d:%s", keyPrefix, idx, pl.ID)
			nestedPlay := false
			_, c := u.clickable(cg, cardKey, func(g layout.Context) layout.Dimensions {
				hover := u.clickState(cardKey).hoverT()
				coverRect := image.Rect(0, 0, cover, cover)
				shadowRRect(g, coverRect, gtx.Dp(unit.Dp(8)), gtx.Dp(unit.Dp(4)), 90)
				withRect(g, coverRect, func(gg layout.Context) layout.Dimensions {
					u.drawCoverState(gg, pl.Name, pl.ID, pl.CoverArt, cover, gtx.Dp(unit.Dp(8)), hover)
					return layout.Dimensions{Size: image.Pt(cover, cover)}
				})
				if u.coverPlayOverlay(g, cardKey+":play", coverRect, cover, th, pl.SongCount == 0, hover, func() {
					u.core.PlayPlaylistByID(pl.ID)
				}) {
					nestedPlay = true
				}
				name := pl.Name
				if name == "" {
					name = i18n.T("Playlist")
				}
				ty := cover + gtx.Dp(unit.Dp(7))
				u.drawTextRow(g, image.Rect(0, ty, cover, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(4))), name, textOptions{size: 15, color: colText})
				u.drawTextRow(g, image.Rect(0, ty+gtx.Sp(15)+gtx.Dp(unit.Dp(5)), cover, cardH), i18n.NSongs(pl.SongCount), textOptions{size: 14, color: colTextDim})
				return layout.Dimensions{Size: image.Pt(cover, cardH)}
			}, nil)
			if c.clicked && !nestedPlay {
				u.core.OpenPlaylist(pl)
			}
			return layout.Dimensions{Size: image.Pt(cover, cardH)}
		})
	}
	return layout.Dimensions{Size: image.Pt(W, totalH)}
}

func (u *UI) playlistsBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	header := u.pageHeaderWithActions(i18n.T("Playlists"), "", 164, 38, func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		H := gtx.Constraints.Max.Y
		if W <= 0 {
			W = gtx.Dp(unit.Dp(164))
		}
		if H <= 0 {
			H = gtx.Dp(unit.Dp(38))
		}
		u.button(gtx, "playlists:new", buttonSpec{Label: i18n.T("New Playlist"), W: W, H: H, Accent: true, TextSize: 14}, th, func() {
			u.openCreatePlaylistModal("")
		})
		return layout.Dimensions{Size: image.Pt(W, H)}
	})
	if snap.PlaylistsLoading && !snap.PlaylistsLoaded {
		return u.vstack(14, header, u.emptyMsg(i18n.T("Loading playlists...")))
	}
	if snap.PlaylistsError != "" {
		return u.vstack(14,
			header,
			u.errorBanner(snap.PlaylistsError, th, func() { u.core.LoadPlaylists() }),
		)
	}
	if len(snap.Playlists) == 0 {
		return u.vstack(14, header, u.emptyMsg(i18n.T("No playlists found.")))
	}
	return u.vstack(16,
		header,
		func(gtx layout.Context) layout.Dimensions {
			return u.playlistGrid(gtx, "playlists", snap.Playlists, th, snap)
		},
	)
}

// --- Search results ---

func (u *UI) searchBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	q := snap.Search.Query
	if q == "" {
		return u.vstack(14,
			u.pageHeader(i18n.T("Search"), ""),
			u.emptyMsg(i18n.T("Type a query above and press Enter to search songs, albums and artists.")),
		)
	}
	if snap.Search.Loading {
		return u.vstack(14, u.pageHeader(i18n.T("Search"), i18n.Tf("Searching for %q...", q)))
	}
	if snap.Search.Error != "" {
		if snap.Search.Error == "not connected" {
			return u.vstack(14, u.pageHeader(i18n.T("Search"), ""), u.emptyMsg(i18n.T("Connect to your server to search your library.")))
		}
		return u.vstack(14,
			u.pageHeader(i18n.T("Search"), ""),
			u.errorBanner(snap.Search.Error, th, func() { u.core.StartSearch(q) }),
		)
	}
	res := snap.Search.Result
	subtitle := q
	if subtitle == "" {
		subtitle = i18n.T("Results")
	}
	children := []layout.Widget{u.pageHeader(i18n.T("Search"), subtitle)}
	if len(res.Artists)+len(res.Albums)+len(res.Songs) == 0 {
		children = append(children, u.emptyMsg(i18n.T("No results found. Try a different search.")))
		return u.vstack(14, children...)
	}
	if len(res.Artists) > 0 {
		children = append(children, u.sectionTitle(i18n.T("Artists")))
		artists := res.Artists
		children = append(children, func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			rowH := gtx.Dp(unit.Dp(42))
			startIdx, endIdx := u.cullItems(len(artists), 0, rowH, virtualListBufferRows)
			for i := startIdx; i < endIdx; i++ {
				ar := artists[i]
				y := i * rowH
				withRect(gtx, image.Rect(0, y, W, y+rowH), func(rg layout.Context) layout.Dimensions {
					rowKey := fmt.Sprintf("search-artist:%d:%s", i, ar.ID)
					nestedPlay := false
					_, c := u.clickable(rg, rowKey, func(g layout.Context) layout.Dimensions {
						name := ar.Name
						if name == "" {
							name = i18n.T("Unknown artist")
						}
						btnSize := minInt(g.Dp(unit.Dp(30)), maxInt(20, rowH-g.Dp(unit.Dp(8))))
						btnX := W - g.Dp(unit.Dp(8)) - btnSize
						nameRight := btnX - g.Dp(unit.Dp(10))
						if W >= g.Dp(unit.Dp(390)) {
							labelW := g.Dp(unit.Dp(58))
							labelRight := btnX - g.Dp(unit.Dp(8))
							labelLeft := labelRight - labelW
							u.drawTextRow(g, image.Rect(labelLeft, 0, labelRight, rowH), i18n.T("Artist"), textOptions{size: 12, color: colMuted, align: text.End})
							nameRight = labelLeft - g.Dp(unit.Dp(8))
						}
						if nameRight < 10+g.Dp(unit.Dp(24)) {
							nameRight = maxInt(10+g.Dp(unit.Dp(24)), btnX-g.Dp(unit.Dp(8)))
						}
						u.drawTextRow(g, image.Rect(10, 0, nameRight, rowH), name, textOptions{size: 14, color: colText})
						btnRect := image.Rect(btnX, (rowH-btnSize)/2, btnX+btnSize, (rowH+btnSize)/2)
						if u.circlePlayButton(g, rowKey+":play", btnRect, th, false, func() {
							u.core.PlayArtistSongs(ar)
						}) {
							nestedPlay = true
						}
						return layout.Dimensions{Size: image.Pt(W, rowH)}
					}, func(g layout.Context, sz image.Point, c *clickArea) {
						fillHoverRRect(g, image.Rectangle{Max: sz}, 8, hoverA(0x0A), c.hoverT())
					})
					if c.clicked && !nestedPlay {
						u.core.OpenArtist(ar)
					}
					if c.rightClicked {
						u.openArtistMenu(ar)
					}
					return layout.Dimensions{Size: image.Pt(W, rowH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(W, len(artists)*rowH)}
		})
	}
	if len(res.Albums) > 0 {
		children = append(children, u.sectionTitle(i18n.T("Albums")))
		albums := res.Albums
		children = append(children, func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			rowH := gtx.Dp(unit.Dp(58))
			startIdx, endIdx := u.cullItems(len(albums), 0, rowH, virtualListBufferRows)
			for i := startIdx; i < endIdx; i++ {
				al := albums[i]
				y := i * rowH
				withRect(gtx, image.Rect(0, y, W, y+rowH), func(rg layout.Context) layout.Dimensions {
					rowKey := fmt.Sprintf("search-album:%d:%s", i, al.ID)
					nestedPlay := false
					_, c := u.clickable(rg, rowKey, func(g layout.Context) layout.Dimensions {
						coverSize := gtxDp(g, 44)
						withRect(g, image.Rect(10, (rowH-coverSize)/2, 10+coverSize, (rowH+coverSize)/2), func(gg layout.Context) layout.Dimensions {
							u.drawCover(gg, al.Name, al.ID, appcore.CoverIDForAlbum(al), coverSize, gtxDp(g, 8))
							return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
						})
						title := al.Name
						if title == "" {
							title = i18n.T("Unknown album")
						}
						artist := al.Artist
						if artist == "" {
							artist = i18n.T("Unknown artist")
						}
						btnSize := minInt(g.Dp(unit.Dp(32)), maxInt(22, rowH-g.Dp(unit.Dp(14))))
						btnX := W - g.Dp(unit.Dp(8)) - btnSize
						textX := 10 + coverSize + 12
						textRight := btnX - g.Dp(unit.Dp(10))
						if W >= g.Dp(unit.Dp(420)) {
							labelW := g.Dp(unit.Dp(64))
							labelRight := btnX - g.Dp(unit.Dp(8))
							labelLeft := labelRight - labelW
							u.drawTextRow(g, image.Rect(labelLeft, 0, labelRight, rowH), i18n.T("Album"), textOptions{size: 12, color: colMuted, align: text.End})
							textRight = labelLeft - g.Dp(unit.Dp(8))
						}
						if textRight < textX+g.Dp(unit.Dp(24)) {
							textRight = maxInt(textX+g.Dp(unit.Dp(24)), btnX-g.Dp(unit.Dp(8)))
						}
						u.drawTextRow(g, image.Rect(textX, 10, textRight, 30), title, textOptions{size: 14, color: colText})
						u.drawTextRow(g, image.Rect(textX, 30, textRight, 48), artist, textOptions{size: 12, color: colMuted})
						btnRect := image.Rect(btnX, (rowH-btnSize)/2, btnX+btnSize, (rowH+btnSize)/2)
						if u.circlePlayButton(g, rowKey+":play", btnRect, th, false, func() {
							u.core.PlayAlbumByID(al.ID)
						}) {
							nestedPlay = true
						}
						return layout.Dimensions{Size: image.Pt(W, rowH)}
					}, func(g layout.Context, sz image.Point, c *clickArea) {
						fillHoverRRect(g, image.Rectangle{Max: sz}, 9, hoverA(0x0A), c.hoverT())
					})
					if c.clicked && !nestedPlay {
						u.core.OpenAlbum(al)
					}
					if c.rightClicked {
						u.openAlbumMenu(al)
					}
					return layout.Dimensions{Size: image.Pt(W, rowH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(W, len(albums)*rowH)}
		})
	}
	if len(res.Songs) > 0 {
		songs := res.Songs
		children = append(children, u.sectionTitle(i18n.T("Songs")), u.songTableWidgetWithPlay("search-songs:"+q, songs, false, th, snap, func(i int) {
			u.core.OpenSong(songs[i])
		}, func(i int) {
			u.core.PlayList(songs, i, false)
		}))
	}
	return u.vstack(10, children...)
}

// --- Detail pages ---

func (u *UI) detailBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	d := snap.Detail
	if d.Loading {
		title := snap.Route.Title
		return u.vstack(20,
			u.pageHeader(title, ""),
			u.emptyMsg(i18n.T("Loading album...")),
		)
	}
	if d.Error != "" {
		return u.vstack(16,
			u.pageHeader(snap.Route.Title, ""),
			u.errorBanner(d.Error, th, func() { u.core.RetryDetail() }),
		)
	}
	switch d.Kind {
	case "album":
		if d.Album == nil {
			return u.vstack(14, u.pageHeader(i18n.T("Album"), ""))
		}
		return u.albumDetailBody(snap, *d.Album, th)
	case "artist":
		if d.Artist == nil {
			return u.vstack(14, u.pageHeader(i18n.T("Artist"), ""))
		}
		return u.artistDetailBody(snap, *d.Artist, th)
	case "playlist":
		if d.Playlist == nil {
			return u.vstack(14, u.pageHeader(i18n.T("Playlist"), ""))
		}
		return u.playlistDetailBody(snap, *d.Playlist, th)
	default:
		return u.vstack(14, u.pageHeader(snap.Route.Title, ""))
	}
}

func (u *UI) detailTitleWidget(txt string) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		size := float32(98)
		// Shrink long display titles in narrow columns instead of wrapping them
		// into overlapping giant lines (Mac's minimumScaleFactor behaviour).
		ref := gtx.Dp(unit.Dp(620))
		if ref > 0 && W < ref {
			size = 98 * float32(W) / float32(ref)
			if size < 52 {
				size = 52
			}
		}
		gtx.Constraints.Min.X = W
		return u.drawText(gtx, txt, textOptions{size: unit.Sp(size), color: colText, heading: true, wrapWords: true})
	}
}

func (u *UI) detailCoverWidget(title, key, coverID string, sizeDP float32) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		innerW := gtx.Constraints.Max.X
		size := gtx.Dp(unit.Dp(sizeDP))
		if size > innerW*62/100 {
			size = innerW * 62 / 100
		}
		if size < gtx.Dp(unit.Dp(150)) {
			size = gtx.Dp(unit.Dp(150))
		}
		gtx.Constraints.Min.X = innerW
		r := image.Rect(0, 0, size, size)
		shadowRRect(gtx, r, gtx.Dp(unit.Dp(12)), gtx.Dp(unit.Dp(10)), 120)
		withRect(gtx, r, func(cg layout.Context) layout.Dimensions {
			u.drawCover(cg, title, key, coverID, size, gtx.Dp(unit.Dp(12)))
			return layout.Dimensions{Size: image.Pt(size, size)}
		})
		return layout.Dimensions{Size: image.Pt(innerW, size)}
	}
}

func (u *UI) resolvedArtistRefs(display, primaryID string, explicit []subsonic.ArtistRef, snap appcore.Snapshot) []subsonic.ArtistRef {
	if len(explicit) > 0 {
		return explicit
	}
	name := strings.TrimSpace(display)
	if name == "" {
		return nil
	}
	parts := strings.Split(name, ";")
	refs := make([]subsonic.ArtistRef, 0, len(parts))
	resolved := false
	for _, part := range parts {
		n := strings.TrimSpace(part)
		if n == "" {
			continue
		}
		id := ""
		for _, a := range snap.LibraryArtists {
			if strings.EqualFold(strings.TrimSpace(a.Name), n) {
				id = a.ID
				resolved = true
				break
			}
		}
		refs = append(refs, subsonic.ArtistRef{ID: id, Name: n})
	}
	if !resolved && primaryID != "" {
		if len(refs) <= 1 {
			return []subsonic.ArtistRef{{ID: primaryID, Name: name}}
		}
		refs[0].ID = primaryID
	}
	if len(refs) == 1 && refs[0].ID == "" && primaryID != "" {
		refs[0].ID = primaryID
	}
	return refs
}

func (u *UI) albumArtistRefs(album subsonic.AlbumWithSongs, snap appcore.Snapshot) []subsonic.ArtistRef {
	if len(album.Artists) > 0 {
		return album.Artists
	}
	for _, song := range album.Songs {
		if len(song.Artists) > 0 {
			return song.Artists
		}
	}
	return u.resolvedArtistRefs(album.Artist, album.ArtistID, nil, snap)
}

func (u *UI) songArtistRefs(song subsonic.Song, snap appcore.Snapshot) []subsonic.ArtistRef {
	return u.resolvedArtistRefs(song.Artist, song.ArtistID, song.Artists, snap)
}

// drawArtistLine draws a single-line list of artist credits where each artist
// with an ID is an independent link. It returns true if a link was clicked.
func (u *UI) drawArtistLine(gtx layout.Context, keyPrefix string, refs []subsonic.ArtistRef, r image.Rectangle, size int, base, hover color.NRGBA) bool {
	if r.Dx() <= 0 || r.Dy() <= 0 {
		return false
	}
	if len(refs) == 0 {
		refs = []subsonic.ArtistRef{{Name: i18n.T("Unknown artist")}}
	}
	clicked := false
	opt := textOptions{size: unit.Sp(size), color: base}
	aw := r.Dx()
	x := 0
	for i, ref := range refs {
		if ref.Name == "" {
			continue
		}
		if i > 0 {
			sepW := u.measureTextExtent(gtx, "; ", aw, opt).X
			if x+sepW > aw {
				break
			}
			u.drawTextRow(gtx, image.Rect(r.Min.X+x, r.Min.Y, r.Min.X+x+sepW, r.Max.Y), "; ", opt)
			x += sepW
		}
		if x >= aw {
			break
		}
		nameW := u.measureTextExtent(gtx, ref.Name, aw, opt).X
		truncated := false
		if x+nameW > aw {
			nameW = aw - x
			truncated = true
		}
		if nameW <= 2 {
			break
		}
		segR := image.Rect(r.Min.X+x, r.Min.Y, r.Min.X+x+nameW, r.Max.Y)
		if ref.ID != "" {
			key := fmt.Sprintf("artistlink:%s:%d", keyPrefix, i)
			withRect(gtx, segR, func(tg layout.Context) layout.Dimensions {
				_, ac := u.clickable(tg, key, func(ig layout.Context) layout.Dimensions {
					col := hoverMix(base, hover, u.clickState(key).hoverT())
					u.drawTextRow(ig, image.Rect(0, 0, segR.Dx(), segR.Dy()), ref.Name, textOptions{size: unit.Sp(size), color: col, truncate: truncated})
					return layout.Dimensions{Size: segR.Size()}
				}, nil)
				if ac.clicked {
					clicked = true
					u.core.OpenArtist(subsonic.Artist{ID: ref.ID, Name: ref.Name})
				}
				return layout.Dimensions{Size: segR.Size()}
			})
		} else {
			u.drawTextRow(gtx, segR, ref.Name, textOptions{size: unit.Sp(size), color: base, truncate: truncated})
		}
		x += nameW
		if truncated {
			break
		}
	}
	return clicked
}

func (u *UI) openSongAlbum(song subsonic.Song) {
	if song.AlbumID == "" {
		return
	}
	u.core.OpenAlbum(subsonic.Album{
		ID:       song.AlbumID,
		Name:     song.Album,
		Artist:   song.Artist,
		ArtistID: song.ArtistID,
		Artists:  song.Artists,
		CoverArt: song.CoverArt,
		Year:     song.Year,
	})
}

// artistMetaWidget renders artist credits as clickable links followed by the
// remaining metadata (year, song count, etc.) with word-style wrapping.
func (u *UI) artistMetaWidget(artists []subsonic.ArtistRef, rest string, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		gtx.Constraints.Min.X = W
		type seg struct {
			text string
			id   string
			name string
			link bool
		}
		var segs []seg
		for i, a := range artists {
			if i > 0 {
				segs = append(segs, seg{text: "; "})
			}
			segs = append(segs, seg{text: a.Name, id: a.ID, name: a.Name, link: a.ID != ""})
		}
		if rest != "" {
			if len(segs) > 0 {
				segs = append(segs, seg{text: " · " + rest})
			} else {
				segs = append(segs, seg{text: rest})
			}
		}
		opt := textOptions{size: 16, color: colTextDim}
		sample := u.measureTextExtent(gtx, "Ag", W, opt)
		lineH := sample.Y + gtx.Dp(unit.Dp(4))
		x, y := 0, 0
		for i, sg := range segs {
			if sg.text == "" {
				continue
			}
			sz := u.measureTextExtent(gtx, sg.text, W, opt)
			if x > 0 && x+sz.X > W {
				x = 0
				y += lineH
			}
			r := image.Rect(x, y, x+sz.X, y+lineH)
			if sg.link {
				key := fmt.Sprintf("artistmeta:%d:%s", i, sg.id)
				withRect(gtx, r, func(tg layout.Context) layout.Dimensions {
					_, c := u.clickable(tg, key, func(ig layout.Context) layout.Dimensions {
						col := hoverMix(colTextDim, th.accent, u.clickState(key).hoverT())
						u.drawTextRow(ig, image.Rect(0, 0, r.Dx(), r.Dy()), sg.text, textOptions{size: 16, color: col})
						return layout.Dimensions{Size: r.Size()}
					}, nil)
					if c.clicked {
						u.core.OpenArtist(subsonic.Artist{ID: sg.id, Name: sg.name})
					}
					return layout.Dimensions{Size: r.Size()}
				})
			} else {
				u.drawTextRow(gtx, r, sg.text, opt)
			}
			x += sz.X
		}
		return layout.Dimensions{Size: image.Pt(W, maxInt(lineH, y+lineH))}
	}
}

func (u *UI) albumDetailBody(snap appcore.Snapshot, album subsonic.AlbumWithSongs, th uiTheme) layout.Widget {
	title := album.Name
	if title == "" {
		title = i18n.T("Album")
	}
	metaParts := make([]string, 0, 4)
	if album.Year > 0 {
		metaParts = append(metaParts, fmt.Sprintf("%d", album.Year))
	}
	count := len(album.Songs)
	if count == 0 {
		count = album.SongCount
	}
	metaParts = append(metaParts, i18n.NSongs(count))
	artists := u.albumArtistRefs(album, snap)
	coverID := album.CoverArt
	if coverID == "" {
		coverID = album.ID
	}
	children := []layout.Widget{
		u.detailCoverWidget(title, album.ID, coverID, 332),
		u.vspace(26),
		u.detailTitleWidget(title),
		u.vspace(6),
		u.artistMetaWidget(artists, strings.Join(metaParts, " · "), th),
		u.vspace(10),
		func(gtx layout.Context) layout.Dimensions {
			H := gtx.Dp(unit.Dp(38))
			btnH := H
			specs := []buttonSpec{
				{Label: i18n.T("Play"), Icon: "play", IconSize: 15, H: btnH, W: gtx.Dp(unit.Dp(104))},
				{Label: i18n.T("Shuffle"), Icon: "shuffle", IconSize: 15, H: btnH, W: gtx.Dp(unit.Dp(148))},
				{Label: i18n.T("Download Album"), Icon: "download", IconSize: 15, H: btnH, W: gtx.Dp(unit.Dp(216))},
			}
			d := u.drawActionButtonsFlow(gtx, "album-actions", specs, th, []func(){
				func() { u.core.PlayList(album.Songs, 0, false) },
				func() { u.core.PlayList(album.Songs, 0, true) },
				func() { u.core.DownloadAlbum(album) },
			})
			return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, d.Size.Y)}
		},
		u.vspace(16),
	}
	if len(album.Songs) == 0 {
		children = append(children, u.emptyMsg(i18n.T("This album has no songs.")))
	} else {
		children = append(children, u.songTableWidget("album:"+album.ID, album.Songs, true, th, snap, func(i int) {
			u.core.PlayList(album.Songs, i, false)
		}))
	}
	return u.vstack(0, children...)
}

func (u *UI) artistDetailBody(snap appcore.Snapshot, artist subsonic.ArtistWithAlbums, th uiTheme) layout.Widget {
	title := artist.Name
	if title == "" {
		title = i18n.T("Unknown artist")
	}
	children := []layout.Widget{
		u.detailCoverWidget(title, artist.ID, artist.CoverArt, 300),
		u.vspace(24),
		u.detailTitleWidget(title),
		u.vspace(6),
		u.textWidget(i18n.NAlbums(len(artist.Albums)), textOptions{size: 16, color: colTextDim}),
		u.vspace(10),
		func(gtx layout.Context) layout.Dimensions {
			H := gtx.Dp(unit.Dp(38))
			specs := []buttonSpec{{Label: i18n.T("Play"), Icon: "play", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(104))}}
			u.drawActionButtons(gtx, "artist-actions", specs, th, []func(){
				func() { u.core.PlayArtistSongs(subsonic.Artist{ID: artist.ID, Name: artist.Name}) },
			})
			return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, H)}
		},
		u.vspace(22),
	}
	if len(artist.Albums) == 0 {
		children = append(children, u.emptyMsg(i18n.T("No albums found yet.")))
	} else {
		children = append(children,
			u.sectionTitle(i18n.T("Albums")),
			u.vspace(10),
			func(gtx layout.Context) layout.Dimensions {
				return u.albumGrid(gtx, "artist-albums:"+artist.ID, artist.Albums, th, snap)
			},
		)
	}
	return u.vstack(0, children...)
}

func (u *UI) playlistDetailBody(snap appcore.Snapshot, playlist subsonic.PlaylistWithSongs, th uiTheme) layout.Widget {
	title := playlist.Name
	if title == "" {
		title = i18n.T("Playlist")
	}
	metaParts := []string{i18n.NSongs(len(playlist.Entries))}
	if playlist.Duration > 0 {
		metaParts = append(metaParts, formatDuration(playlist.Duration))
	} else {
		total := 0
		for _, song := range playlist.Entries {
			total += song.Duration
		}
		if total > 0 {
			metaParts = append(metaParts, formatDuration(total))
		}
	}
	coverID := playlist.CoverArt
	if coverID == "" {
		coverID = playlist.ID
	}
	children := []layout.Widget{
		u.detailCoverWidget(title, playlist.ID, coverID, 300),
		u.vspace(24),
		u.detailTitleWidget(title),
		u.vspace(6),
		u.wrappedTextWidget(strings.Join(metaParts, " · "), textOptions{size: 16, color: colTextDim, wrapWords: true}, 900),
		u.vspace(10),
		func(gtx layout.Context) layout.Dimensions {
			H := gtx.Dp(unit.Dp(38))
			specs := []buttonSpec{
				{Label: i18n.T("Play"), Icon: "play", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(104)), Disabled: len(playlist.Entries) == 0},
				{Label: i18n.T("Shuffle"), Icon: "shuffle", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(148)), Disabled: len(playlist.Entries) == 0},
				{Label: i18n.T("Download"), Icon: "download", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(136)), Disabled: len(playlist.Entries) == 0},
				{Label: i18n.T("Rename"), Icon: "note", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(136))},
				{Label: i18n.T("Delete"), Icon: "close", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(126))},
			}
			d := u.drawActionButtonsFlow(gtx, "playlist-actions", specs, th, []func(){
				func() { u.core.PlayList(playlist.Entries, 0, false) },
				func() { u.core.PlayList(playlist.Entries, 0, true) },
				func() { u.core.DownloadPlaylist(playlist) },
				func() { u.openRenamePlaylistModal(playlist.ID, playlist.Name) },
				func() { u.openDeletePlaylistModal(playlist.ID, playlist.Name) },
			})
			return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, d.Size.Y)}
		},
		u.vspace(16),
	}
	if len(playlist.Entries) == 0 {
		children = append(children, u.emptyMsg(i18n.T("No songs in this playlist.")))
	} else {
		children = append(children, u.playlistSongsTableWidget(playlist, th, snap))
	}
	return u.vstack(0, children...)
}

func (u *UI) trackHead(gtx layout.Context) layout.Dimensions {
	return u.trackHeadStyled(gtx, true)
}

func (u *UI) trackHeadStyled(gtx layout.Context, showTrackNumber bool) layout.Dimensions {
	return u.trackHeadStyledTrailing(gtx, showTrackNumber, 0)
}

func (u *UI) trackHeadStyledTrailing(gtx layout.Context, showTrackNumber bool, trailing int) layout.Dimensions {
	W := gtx.Constraints.Max.X
	H := gtx.Dp(unit.Dp(38))
	gtx.Constraints.Min.X = W
	artistX, ratingX, timeX := trackColumnsWithTrailing(gtx, W, trailing)
	fillRect(gtx, image.Rect(0, 0, W, 1), whiteA(0x14))
	fillRect(gtx, image.Rect(0, H-1, W, H), whiteA(0x14))
	if showTrackNumber {
		u.drawTextRow(gtx, image.Rect(gtx.Dp(unit.Dp(24)), 0, gtx.Dp(unit.Dp(54)), H), "#", textOptions{size: 13, color: colTextDim, bold: true})
	}
	u.drawTextRow(gtx, image.Rect(gtx.Dp(unit.Dp(60)), 0, artistX, H), i18n.T("Title"), textOptions{size: 13, color: colTextDim, bold: true})
	u.drawTextRow(gtx, image.Rect(artistX, 0, ratingX, H), i18n.T("Artist"), textOptions{size: 13, color: colTextDim, bold: true})
	u.drawTextRow(gtx, image.Rect(ratingX, 0, timeX, H), "Rating", textOptions{size: 13, color: colTextDim, bold: true})
	timeRight := W - trailing
	if timeRight < timeX {
		timeRight = W
	}
	u.drawTextRow(gtx, image.Rect(timeX, 0, timeRight, H), i18n.T("Time"), textOptions{size: 13, color: colTextDim, bold: true, align: text.End})
	return layout.Dimensions{Size: image.Pt(W, H)}
}

// songTableWidget draws the table head and its rows as one block, edge to edge.
func (u *UI) songTableWidget(keyPrefix string, songs []subsonic.Song, showTrackNumbers bool, th uiTheme, snap appcore.Snapshot, onPlay func(int)) layout.Widget {
	return u.songTableWidgetWithPlay(keyPrefix, songs, showTrackNumbers, th, snap, onPlay, nil)
}

func (u *UI) songTableWidgetWithPlay(keyPrefix string, songs []subsonic.Song, showTrackNumbers bool, th uiTheme, snap appcore.Snapshot, onPlay func(int), onRowPlay func(int)) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		gtx.Constraints.Min.X = W
		rowH := gtx.Dp(unit.Dp(40))
		trailing := 0
		if onRowPlay != nil {
			trailing = trackPlayButtonSize(gtx, rowH) + gtx.Dp(unit.Dp(12))
		}
		head := u.trackHeadStyledTrailing(gtx, showTrackNumbers, trailing)
		yStart := head.Size.Y
		totalH := yStart + len(songs)*rowH
		startIdx, endIdx := u.cullItems(len(songs), yStart, rowH, virtualListBufferRows)
		for idx := startIdx; idx < endIdx; idx++ {
			song := songs[idx]
			y := yStart + idx*rowH
			r := image.Rect(0, y, W, y+rowH)
			withRect(gtx, r, func(rg layout.Context) layout.Dimensions {
				num := idx + 1
				if showTrackNumbers && song.Track > 0 {
					num = song.Track
				}
				var play *trackRowPlay
				if onRowPlay != nil {
					rowIdx := idx
					play = &trackRowPlay{
						Key: fmt.Sprintf("%s:play:%d", keyPrefix, rowIdx),
						OnClick: func() {
							onRowPlay(rowIdx)
						},
					}
				}
				u.trackRowExWithPlay(rg, fmt.Sprintf("%s:%d", keyPrefix, idx), song, num, th, snap, func() {
					if onPlay != nil {
						onPlay(idx)
					}
				}, !showTrackNumbers, play)
				return layout.Dimensions{Size: r.Size()}
			})
		}
		return layout.Dimensions{Size: image.Pt(W, totalH)}
	}
}

func (u *UI) drawActionButtons(gtx layout.Context, keyPrefix string, specs []buttonSpec, th uiTheme, fns []func()) layout.Dimensions {
	H := 36
	if len(specs) > 0 && specs[0].H > 0 {
		H = specs[0].H
	}
	x := 0
	for i, spec := range specs {
		sp := spec
		idx := i
		w := sp.W
		if w == 0 {
			w = gtx.Dp(unit.Dp(112))
			if sp.Label == i18n.T("Shuffle") {
				w = gtx.Dp(unit.Dp(126))
			}
		}
		sp.W = w
		sp.H = H
		withRect(gtx, image.Rect(x, 0, x+w, H), func(g layout.Context) layout.Dimensions {
			var fn func()
			if idx < len(fns) {
				fn = fns[idx]
			}
			u.button(g, fmt.Sprintf("%s:%d", keyPrefix, idx), sp, th, fn)
			return layout.Dimensions{Size: image.Pt(w, H)}
		})
		x += w + gtx.Dp(unit.Dp(10))
	}
	return layout.Dimensions{Size: image.Pt(x, H)}
}

// drawActionButtonsFlow lays out action buttons in rows, wrapping when the
// available width is too narrow for a single line.
func (u *UI) drawActionButtonsFlow(gtx layout.Context, keyPrefix string, specs []buttonSpec, th uiTheme, fns []func()) layout.Dimensions {
	W := gtx.Constraints.Max.X
	if W <= 0 {
		W = gtx.Constraints.Min.X
	}
	if W > 0 {
		gtx.Constraints.Min.X = W
	}
	H := 36
	if len(specs) > 0 && specs[0].H > 0 {
		H = specs[0].H
	}
	gapX := gtx.Dp(unit.Dp(10))
	gapY := gtx.Dp(unit.Dp(8))
	x, y := 0, 0
	for i, spec := range specs {
		sp := spec
		idx := i
		w := sp.W
		if w == 0 {
			w = gtx.Dp(unit.Dp(112))
			if sp.Label == i18n.T("Shuffle") {
				w = gtx.Dp(unit.Dp(126))
			}
		}
		sp.W = w
		sp.H = H
		if x > 0 && W > 0 && x+w > W {
			x = 0
			y += H + gapY
		}
		withRect(gtx, image.Rect(x, y, x+w, y+H), func(g layout.Context) layout.Dimensions {
			var fn func()
			if idx < len(fns) {
				fn = fns[idx]
			}
			u.button(g, fmt.Sprintf("%s:%d", keyPrefix, idx), sp, th, fn)
			return layout.Dimensions{Size: image.Pt(w, H)}
		})
		x += w + gapX
	}
	return layout.Dimensions{Size: image.Pt(maxInt(W, x), y+H)}
}

func parseHexColor(hex string) color.NRGBA {
	r, g, b := appcore.AccentRGB(hex)
	return color.NRGBA{R: uint8(r * 255), G: uint8(g * 255), B: uint8(b * 255), A: 255}
}

// keep some helpers/imports referenced
var (
	_ = playback.RepeatOff
	_ = pointer.CursorPointer
)
