package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"io"
	"math"
	"sort"
	"strconv"
	"strings"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/downloads"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/f32"
	"gioui.org/font"
	"gioui.org/io/clipboard"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/text"
	"gioui.org/unit"
	"gioui.org/widget"
)

var (
	settingsWarnColor = color.NRGBA{R: 0xFF, G: 0xB0, B: 0x4A, A: 0xFF}
	settingsOKColor   = color.NRGBA{R: 0x35, G: 0xD7, B: 0x7A, A: 0xFF}
	settingsDestruct  = color.NRGBA{R: 0x8E, G: 0x25, B: 0x30, A: 0xF2}
)

type settingsPaneDef struct {
	id    string
	label string
	icon  string
}

type logLayoutKey struct {
	count     int
	width     int
	firstTime int64
	firstMsg  string
	lastTime  int64
	lastMsg   string
	metric    unit.Metric
}

var settingsPaneDefs = []settingsPaneDef{
	{id: "servers", label: "Servers", icon: "server"},
	{id: "playback", label: "Playback", icon: "play"},
	{id: "lyrics", label: "Lyrics", icon: "lyrics"},
	{id: "library", label: "Library", icon: "grid"},
	{id: "home", label: "Home", icon: "home"},
	{id: "downloads", label: "Downloads", icon: "download"},
	{id: "made", label: "Made For You", icon: "sparkle"},
	{id: "lastfm", label: "Last.fm", icon: "heart"},
	{id: "radar", label: "Release Radar", icon: "radar"},
	{id: "appearance", label: "Appearance", icon: "gear"},
	{id: "translation", label: "Lyrics Translation", icon: "search"},
	{id: "developer", label: "Developer", icon: "menu"},
	{id: "about", label: "About", icon: "disc"},
}

func (u *UI) settingsSwitchPane(id string) {
	if u.settingsPane == id {
		return
	}
	u.settingsPane = id
	u.settingsDeleteDownloadsConfirm = false
	u.settingsClearCacheConfirm = false
	u.settingsCacheCleared = false
	u.settingsLogoutConfirm = false
	u.settingsGenrePickerOpen = false
	u.settingsVersionCopied = false
	u.settingsLogsCopied = false
}

func (u *UI) settingsPrefillOnce(key, value string) {
	if u.settingsInit == nil {
		u.settingsInit = map[string]bool{}
	}
	if u.settingsInit[key] {
		return
	}
	u.settingsInit[key] = true
	u.setEditorText(key, value)
}

// --- Settings shared widgets ---

func (u *UI) settingsCard(title string, children ...layout.Widget) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(420))
		}
		gtx.Constraints.Min.X = W
		cgtx := gtx
		cgtx.Constraints.Min = image.Pt(W, 0)
		cgtx.Constraints.Max = image.Pt(W, 1<<20)
		content := func(g layout.Context) layout.Dimensions {
			return layout.Inset{Top: unit.Dp(16), Bottom: unit.Dp(16), Left: unit.Dp(16), Right: unit.Dp(16)}.Layout(g, func(ig layout.Context) layout.Dimensions {
				iw := ig.Constraints.Max.X
				if iw <= 0 {
					iw = ig.Constraints.Min.X
				}
				ig.Constraints.Min.X = iw
				list := make([]layout.Widget, 0, len(children)+1)
				if title != "" {
					list = append(list, func(tg layout.Context) layout.Dimensions {
						tw := tg.Constraints.Max.X
						if tw <= 0 {
							tw = tg.Constraints.Min.X
						}
						if tw <= 0 {
							tw = tg.Dp(unit.Dp(400))
						}
						tg.Constraints.Min.X = tw
						d := u.drawTextFlow(tg, 0, 0, tw, title, textOptions{size: 16, color: colText, bold: true})
						return layout.Dimensions{Size: image.Pt(tw, d.Size.Y+tg.Dp(unit.Dp(2)))}
					})
				}
				list = append(list, children...)
				return u.vstack(10, list...)(ig)
			})
		}
		m := op.Record(gtx.Ops)
		d := content(cgtx)
		call := m.Stop()
		h := d.Size.Y
		glassPanel(gtx, image.Rect(0, 0, W, h), 16)
		call.Add(gtx.Ops)
		return layout.Dimensions{Size: image.Pt(W, h)}
	}
}

func (u *UI) settingsNote(txt string, c color.NRGBA) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		d := u.drawTextFlow(gtx, 0, 0, W, txt, textOptions{size: 12, color: c, wrapWords: true})
		return layout.Dimensions{Size: image.Pt(W, d.Size.Y)}
	}
}

func (u *UI) settingsSubLabel(txt string) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		d := u.drawTextFlow(gtx, 0, 0, W, txt, textOptions{size: 13, color: colTextDim, bold: true})
		return layout.Dimensions{Size: image.Pt(W, d.Size.Y)}
	}
}

func (u *UI) settingsDivider() layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		fillRect(gtx, image.Rect(0, 0, W, 1), whiteA(0x16))
		return layout.Dimensions{Size: image.Pt(W, 1)}
	}
}

func (u *UI) settingsField(key, label, hint string, secret bool, th uiTheme, onChange, onSubmit func(string)) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		labelH := gtx.Dp(unit.Dp(18))
		fieldH := gtx.Dp(unit.Dp(40))
		if label != "" {
			u.drawTextRow(gtx, image.Rect(0, 0, W, labelH), label, textOptions{size: 12, color: colMuted})
		} else {
			labelH = 0
		}
		withRect(gtx, image.Rect(0, labelH, W, labelH+fieldH), func(g layout.Context) layout.Dimensions {
			u.drawEditor(g, key, hint, W, fieldH, secret, th, 14, onChange, onSubmit, nil, nil)
			return layout.Dimensions{Size: image.Pt(W, fieldH)}
		})
		return layout.Dimensions{Size: image.Pt(W, labelH+fieldH)}
	}
}

func (u *UI) settingsRow(title, detail string, controlW int, th uiTheme, control func(layout.Context) layout.Dimensions) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(46))
		if detail != "" {
			H = gtx.Dp(unit.Dp(56))
		}
		if controlW <= 0 {
			controlW = 190
		}
		cw := gtx.Dp(unit.Dp(float32(controlW)))
		textRight := W - cw - gtx.Dp(unit.Dp(10))
		if textRight < gtx.Dp(unit.Dp(80)) {
			textRight = W
		}
		if detail == "" {
			u.drawTextRow(gtx, image.Rect(0, 0, textRight, H), title, textOptions{size: 14, color: colText})
		} else {
			u.drawTextRow(gtx, image.Rect(0, gtx.Dp(unit.Dp(4)), textRight, H-gtx.Dp(unit.Dp(18))), title, textOptions{size: 14, color: colText})
			u.drawTextRow(gtx, image.Rect(0, H-gtx.Dp(unit.Dp(23)), textRight, H-gtx.Dp(unit.Dp(3))), detail, textOptions{size: 12, color: colMuted})
		}
		if control != nil {
			withRect(gtx, image.Rect(W-cw, 0, W, H), func(cg layout.Context) layout.Dimensions {
				control(cg)
				return layout.Dimensions{Size: image.Pt(cw, H)}
			})
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) settingsValueRow(label, value string) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(34))
		leftW := W * 58 / 100
		u.drawTextRow(gtx, image.Rect(0, 0, leftW, H), label, textOptions{size: 14, color: colText})
		u.drawTextRow(gtx, image.Rect(leftW, 0, W, H), value, textOptions{size: 14, color: colTextDim, align: text.End})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) settingsToggleRow(key, title, detail string, on bool, th uiTheme, onChange func(bool)) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(46))
		if detail != "" {
			H = gtx.Dp(unit.Dp(58))
		}
		textRight := W - 52
		if textRight < 60 {
			textRight = W
		}
		if detail == "" {
			u.drawTextRow(gtx, image.Rect(0, 0, textRight, H), title, textOptions{size: 14, color: colText})
		} else {
			u.drawTextRow(gtx, image.Rect(0, gtx.Dp(unit.Dp(6)), textRight, H-gtx.Dp(unit.Dp(18))), title, textOptions{size: 14, color: colText})
			u.drawTextRow(gtx, image.Rect(0, H-gtx.Dp(unit.Dp(23)), textRight, H-gtx.Dp(unit.Dp(3))), detail, textOptions{size: 12, color: colMuted})
		}
		const swW, swH = 42, 24
		withRect(gtx, image.Rect(W-swW-10, (H-swH)/2, W-10, (H-swH)/2+swH), func(g layout.Context) layout.Dimensions {
			u.drawSwitch(g, key, on, th, onChange)
			return layout.Dimensions{Size: image.Pt(swW, swH)}
		})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) settingsSelectRow(key, title, detail string, selected bool, th uiTheme, onClick func()) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(42))
		if detail != "" {
			H = gtx.Dp(unit.Dp(52))
		}
		content := func(g layout.Context) layout.Dimensions {
			textRight := W - 40
			if detail == "" {
				u.drawTextRow(g, image.Rect(12, 0, textRight, H), title, textOptions{size: 14, color: colText})
			} else {
				u.drawTextRow(g, image.Rect(12, gtx.Dp(unit.Dp(4)), textRight, H-gtx.Dp(unit.Dp(18))), title, textOptions{size: 14, color: colText})
				u.drawTextRow(g, image.Rect(12, H-gtx.Dp(unit.Dp(22)), textRight, H-gtx.Dp(unit.Dp(3))), detail, textOptions{size: 12, color: colMuted})
			}
			if selected {
				cs := gtx.Dp(unit.Dp(16))
				cr := image.Rect(W-cs-14, (H-cs)/2, W-14, (H-cs)/2+cs)
				drawSettingsCheck(g, cr, th.accent)
			}
			return layout.Dimensions{Size: image.Pt(W, H)}
		}
		bg := func(g layout.Context, sz image.Point, c *clickArea) {
			rr := image.Rectangle{Max: sz}
			if selected {
				fillRRect(g, rr, 10, withAlpha(th.accent, 0x26))
				strokeRRect(g, image.Rect(0, 0, sz.X-1, sz.Y-1), 10, 1, withAlpha(th.accent, 0x4A))
			} else if c.hoverT() > 0.001 {
				fillHoverRRect(g, rr, 10, hoverA(0x0C), c.hoverT())
			}
		}
		_, c := u.clickable(gtx, key, content, bg)
		if c.clicked && onClick != nil {
			onClick()
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) settingsCheckRow(key, title, detail string, checked bool, th uiTheme, onClick func()) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(42))
		if detail != "" {
			H = gtx.Dp(unit.Dp(52))
		}
		content := func(g layout.Context) layout.Dimensions {
			box := gtx.Dp(unit.Dp(18))
			br := image.Rect(12, (H-box)/2, 12+box, (H-box)/2+box)
			drawSettingsCheckbox(g, br, checked, th)
			textX := 12 + box + gtx.Dp(unit.Dp(10))
			textRight := W - 10
			if detail == "" {
				u.drawTextRow(g, image.Rect(textX, 0, textRight, H), title, textOptions{size: 14, color: colText})
			} else {
				u.drawTextRow(g, image.Rect(textX, gtx.Dp(unit.Dp(4)), textRight, H-gtx.Dp(unit.Dp(18))), title, textOptions{size: 14, color: colText})
				u.drawTextRow(g, image.Rect(textX, H-gtx.Dp(unit.Dp(22)), textRight, H-gtx.Dp(unit.Dp(3))), detail, textOptions{size: 12, color: colMuted})
			}
			return layout.Dimensions{Size: image.Pt(W, H)}
		}
		bg := func(g layout.Context, sz image.Point, c *clickArea) {
			fillHoverRRect(g, image.Rectangle{Max: sz}, 10, hoverA(0x0C), c.hoverT())
		}
		_, c := u.clickable(gtx, key, content, bg)
		if c.clicked && onClick != nil {
			onClick()
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

type settingsChipOption struct {
	Value string
	Label string
}

func (u *UI) settingsChips(keyPrefix string, options []settingsChipOption, selected string, th uiTheme, onSelect func(string)) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(360))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(32))
		gap := gtx.Dp(unit.Dp(8))
		rowGap := gtx.Dp(unit.Dp(6))
		x, y := 0, 0
		for _, opt := range options {
			o := opt
			w := gtx.Dp(unit.Dp(float32(len([]rune(o.Label)))*7.0 + 26))
			minW := gtx.Dp(unit.Dp(50))
			if w < minW {
				w = minW
			}
			if w > W {
				w = W
			}
			if x > 0 && x+w > W {
				x = 0
				y += H + rowGap
			}
			withRect(gtx, image.Rect(x, y, x+w, y+H), func(g layout.Context) layout.Dimensions {
				u.button(g, fmt.Sprintf("%s:%s", keyPrefix, o.Value), buttonSpec{
					Label:    o.Label,
					W:        w,
					H:        H,
					Active:   o.Value == selected,
					TextSize: 13,
				}, th, func() {
					if onSelect != nil {
						onSelect(o.Value)
					}
				})
				return layout.Dimensions{Size: image.Pt(w, H)}
			})
			x += w + gap
		}
		totalH := 0
		if len(options) > 0 {
			totalH = y + H
		}
		return layout.Dimensions{Size: image.Pt(W, totalH)}
	}
}

func (u *UI) settingsChoiceRow(title, detail, keyPrefix string, options []settingsChipOption, selected string, th uiTheme, onSelect func(string)) layout.Widget {
	parts := make([]layout.Widget, 0, 3)
	if title != "" {
		parts = append(parts, u.settingsNote(title, colText))
	}
	if detail != "" {
		parts = append(parts, u.settingsNote(detail, colMuted))
	}
	parts = append(parts, u.settingsChips(keyPrefix, options, selected, th, onSelect))
	return u.vstack(6, parts...)
}

type settingsAction struct {
	Key     string
	Spec    buttonSpec
	OnClick func()
}

func (u *UI) settingsActions(th uiTheme, actions ...settingsAction) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(360))
		}
		gtx.Constraints.Min.X = W
		gapX := gtx.Dp(unit.Dp(10))
		gapY := gtx.Dp(unit.Dp(8))
		x, y := 0, 0
		rowH := gtx.Dp(unit.Dp(36))
		for _, a := range actions {
			act := a
			sp := act.Spec
			if sp.H == 0 {
				sp.H = gtx.Dp(unit.Dp(36))
			}
			if sp.TextSize == 0 {
				sp.TextSize = 13
			}
			rowH = sp.H
			w := sp.W
			if w == 0 {
				base := len([]rune(sp.Label))*8 + 28
				if sp.Icon != "" {
					base += 22
				}
				if base < 56 {
					base = 56
				}
				w = gtx.Dp(unit.Dp(float32(base)))
			}
			if w > W {
				w = W
			}
			if x > 0 && x+w > W {
				x = 0
				y += rowH + gapY
			}
			sp.W = w
			withRect(gtx, image.Rect(x, y, x+w, y+sp.H), func(g layout.Context) layout.Dimensions {
				u.button(g, act.Key, sp, th, act.OnClick)
				return layout.Dimensions{Size: image.Pt(w, sp.H)}
			})
			x += w + gapX
		}
		totalH := 0
		if len(actions) > 0 {
			totalH = y + rowH
		}
		return layout.Dimensions{Size: image.Pt(W, totalH)}
	}
}

func (u *UI) settingsOffsetControl(valueText, keyMinus, keyPlus string, th uiTheme, onMinus, onPlus func()) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		H := gtx.Constraints.Max.Y
		if W <= 0 {
			W = gtx.Dp(unit.Dp(190))
		}
		if H <= 0 {
			H = gtx.Dp(unit.Dp(42))
		}
		btnW := gtx.Dp(unit.Dp(34))
		btnH := gtx.Dp(unit.Dp(30))
		gap := gtx.Dp(unit.Dp(6))
		y := (H - btnH) / 2
		withRect(gtx, image.Rect(0, y, btnW, y+btnH), func(g layout.Context) layout.Dimensions {
			u.button(g, keyMinus, buttonSpec{Label: "−", W: btnW, H: btnH, TextSize: 16}, th, onMinus)
			return layout.Dimensions{Size: image.Pt(btnW, btnH)}
		})
		u.drawTextRow(gtx, image.Rect(btnW+gap, 0, W-btnW-gap, H), valueText, textOptions{size: 14, color: colText, align: text.Middle})
		withRect(gtx, image.Rect(W-btnW, y, W, y+btnH), func(g layout.Context) layout.Dimensions {
			u.button(g, keyPlus, buttonSpec{Label: "+", W: btnW, H: btnH, TextSize: 16}, th, onPlus)
			return layout.Dimensions{Size: image.Pt(btnW, btnH)}
		})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) settingsBullet(txt string) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		dot := gtx.Dp(unit.Dp(4))
		dy := gtx.Sp(13)/2 - dot/2
		if dy < 2 {
			dy = 2
		}
		fillRRect(gtx, image.Rect(2, dy, 2+dot, dy+dot), dot/2, colMuted)
		textX := gtx.Dp(unit.Dp(14))
		tw := W - textX
		if tw < 40 {
			tw = 40
		}
		d := u.drawTextFlow(gtx, textX, 0, tw, txt, textOptions{size: 13, color: colTextDim, wrapWords: true})
		return layout.Dimensions{Size: image.Pt(W, maxInt(d.Size.Y, gtx.Dp(unit.Dp(14))))}
	}
}

func (u *UI) settingsStepHeader(num, txt string, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(22))
		nw := gtx.Dp(unit.Dp(20))
		u.drawTextRow(gtx, image.Rect(0, 0, nw, H), num, textOptions{size: 13, color: th.accent, bold: true})
		u.drawTextRow(gtx, image.Rect(nw, 0, W, H), txt, textOptions{size: 14, color: colText, bold: true})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) settingsLinkRow(key, label, url string, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(42))
		content := func(g layout.Context) layout.Dimensions {
			col := hoverMix(colText, th.accent, u.clickState(key).hoverT())
			u.drawTextRow(g, image.Rect(8, 0, W-36, H), label, textOptions{size: 14, color: col})
			u.drawIconTintCentered(g, image.Rect(W-34, 0, W-8, H), "chevron-right", 14, colMuted)
			return layout.Dimensions{Size: image.Pt(W, H)}
		}
		_, c := u.clickable(gtx, key, content, func(g layout.Context, sz image.Point, c *clickArea) {
			fillHoverRRect(g, image.Rectangle{Max: sz}, 9, hoverA(0x0C), c.hoverT())
		})
		if c.clicked {
			_ = u.core.OpenURL(url)
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) settingsPaneHeading(title string) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		d := u.drawTextFlow(gtx, 0, 0, W, title, textOptions{size: 34, color: colText, heading: true})
		return layout.Dimensions{Size: image.Pt(W, d.Size.Y+gtx.Dp(unit.Dp(4)))}
	}
}

func drawSettingsCheck(g layout.Context, r image.Rectangle, c color.NRGBA) {
	if r.Dx() <= 0 || r.Dy() <= 0 {
		return
	}
	x0 := r.Min.X + r.Dx()*20/100
	x1 := r.Min.X + r.Dx()*42/100
	x2 := r.Min.X + r.Dx()*82/100
	y0 := r.Min.Y + r.Dy()*24/100
	y1 := r.Min.Y + r.Dy()*52/100
	y2 := r.Min.Y + r.Dy()*78/100
	var p clip.Path
	p.Begin(g.Ops)
	p.MoveTo(f32.Pt(float32(x0), float32(y1)))
	p.LineTo(f32.Pt(float32(x1), float32(y2)))
	p.LineTo(f32.Pt(float32(x2), float32(y0)))
	defer clip.Stroke{Path: p.End(), Width: float32(maxInt(2, r.Dx()/8))}.Op().Push(g.Ops).Pop()
	paint.Fill(g.Ops, c)
}

func drawSettingsCheckbox(g layout.Context, r image.Rectangle, checked bool, th uiTheme) {
	if checked {
		fillRRect(g, r, 5, th.accent)
		drawSettingsCheck(g, r, th.accentFg)
		return
	}
	fillRRect(g, r, 5, color.NRGBA{R: 0x1B, G: 0x1A, B: 0x20, A: 0xE0})
	strokeRRect(g, image.Rect(r.Min.X, r.Min.Y, r.Max.X-1, r.Max.Y-1), 5, 1, whiteA(0x3A))
}

func (u *UI) spinControl(gtx layout.Context, key string, value, min, max, step int, th uiTheme, enabled bool, onChange func(int)) layout.Dimensions {
	regionW := gtx.Constraints.Max.X
	regionH := gtx.Constraints.Max.Y
	if regionW <= 0 {
		regionW = gtx.Dp(unit.Dp(230))
	}
	if regionH <= 0 {
		regionH = gtx.Dp(unit.Dp(42))
	}
	ctrlW := gtx.Dp(unit.Dp(168))
	ctrlH := gtx.Dp(unit.Dp(34))
	if ctrlW > regionW {
		ctrlW = regionW
	}
	x0 := regionW - ctrlW
	y0 := (regionH - ctrlH) / 2
	withRect(gtx, image.Rect(x0, y0, x0+ctrlW, y0+ctrlH), func(g layout.Context) layout.Dimensions {
		btn := gtx.Dp(unit.Dp(34))
		if btn*2 > ctrlW {
			btn = ctrlW / 2
		}
		withRect(g, image.Rect(0, 0, btn, ctrlH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, key+":minus", buttonSpec{Icon: "chevron-left", IconSize: 14, W: btn, H: ctrlH, Flat: true, Disabled: !enabled || value <= min}, th, func() {
				nv := value - step
				if nv < min {
					nv = min
				}
				onChange(nv)
			})
			return layout.Dimensions{Size: image.Pt(btn, ctrlH)}
		})
		box := image.Rect(btn+3, 2, ctrlW-btn-3, ctrlH-2)
		boxFill := color.NRGBA{R: 0x1B, G: 0x1A, B: 0x20, A: 0xF0}
		valColor := colText
		if !enabled {
			boxFill.A = 0x80
			valColor = colFaint
		}
		fillRRect(g, box, 8, boxFill)
		strokeRRect(g, image.Rect(box.Min.X, box.Min.Y, box.Max.X-1, box.Max.Y-1), 8, 1, colGlassEdge)
		u.drawTextRow(g, image.Rect(box.Min.X, box.Min.Y, box.Max.X, box.Max.Y), fmt.Sprintf("%d", value), textOptions{size: 15, color: valColor, align: text.Middle})
		withRect(g, image.Rect(ctrlW-btn, 0, ctrlW, ctrlH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, key+":plus", buttonSpec{Icon: "chevron-right", IconSize: 14, W: btn, H: ctrlH, Flat: true, Disabled: !enabled || value >= max}, th, func() {
				nv := value + step
				if nv > max {
					nv = max
				}
				onChange(nv)
			})
			return layout.Dimensions{Size: image.Pt(btn, ctrlH)}
		})
		return layout.Dimensions{Size: image.Pt(ctrlW, ctrlH)}
	})
	return layout.Dimensions{Size: image.Pt(regionW, regionH)}
}

func (u *UI) fillServerForm(id string) {
	snap := u.core.Snapshot()
	for _, srv := range snap.Cfg.Servers {
		if srv.ID != id {
			continue
		}
		name := srv.FriendlyName
		if name == "Server" {
			name = ""
		}
		u.setEditorText("settings:server:name", name)
		u.setEditorText("settings:server:url", srv.URL)
		u.setEditorText("settings:server:user", srv.Username)
		secret := u.core.ServerSecret(srv.ID)
		u.setEditorText("settings:server:pass", secret.Password)
		return
	}
}

// --- Settings root ---

func (u *UI) settingsBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		H := gtx.Constraints.Max.Y
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if H <= 0 {
			H = gtx.Constraints.Min.Y
		}
		if W <= 0 || H <= 0 {
			return layout.Dimensions{Size: image.Pt(W, H)}
		}
		gtx.Constraints.Min = image.Pt(W, H)
		gtx.Constraints.Max = image.Pt(W, H)

		if u.settingsPane == "" {
			u.settingsPane = "servers"
		}
		valid := false
		for _, p := range settingsPaneDefs {
			if p.id == u.settingsPane {
				valid = true
				break
			}
		}
		if !valid {
			u.settingsPane = "servers"
		}

		navW := gtx.Dp(unit.Dp(230))
		if W < gtx.Dp(unit.Dp(620)) {
			navW = gtx.Dp(unit.Dp(76))
		}
		if navW > W/2 {
			navW = W / 2
		}
		compact := navW < gtx.Dp(unit.Dp(120))

		// Sidebar
		withRect(gtx, image.Rect(0, 0, navW, H), func(g layout.Context) layout.Dimensions {
			fillRect(g, image.Rect(0, 0, navW, H), whiteA(0x08))
			titleH := g.Dp(unit.Dp(64))
			if compact {
				u.drawIconTintCentered(g, image.Rect(0, g.Dp(unit.Dp(10)), navW, g.Dp(unit.Dp(52))), "gear", 18, colText)
				titleH = g.Dp(unit.Dp(56))
			} else {
				u.drawTextAt(g, g.Dp(unit.Dp(18)), g.Dp(unit.Dp(12)), i18n.T("Settings"), textOptions{size: 38, color: colText, heading: true})
			}
			navTop := titleH
			navH := H - navTop - g.Dp(unit.Dp(6))
			if navH < g.Dp(unit.Dp(40)) {
				navH = g.Dp(unit.Dp(40))
			}
			withRect(g, image.Rect(0, navTop, navW, navTop+navH), func(ng layout.Context) layout.Dimensions {
				u.scrollArea(ng, "settings:nav:scroll", func(cg layout.Context) layout.Dimensions {
					cw := cg.Constraints.Max.X
					if cw <= 0 {
						cw = navW
					}
					rowH := cg.Dp(unit.Dp(34))
					gap := cg.Dp(unit.Dp(2))
					padX := cg.Dp(unit.Dp(10))
					y := cg.Dp(unit.Dp(4))
					for _, pd := range settingsPaneDefs {
						p := pd
						active := u.settingsPane == p.id
						r := image.Rect(padX, y, cw-padX, y+rowH)
						withRect(cg, r, func(rg layout.Context) layout.Dimensions {
							_, c := u.clickable(rg, "settings:nav:"+p.id, func(ig layout.Context) layout.Dimensions {
								if compact {
									tint := th.accent
									if active {
										tint = th.accentFg
									}
									u.drawIconTintCentered(ig, image.Rect(0, 0, r.Dx(), r.Dy()), p.icon, 16, tint)
									return layout.Dimensions{Size: r.Size()}
								}
								iconTint := th.accent
								textCol := colText
								if active {
									iconTint = th.accentFg
									textCol = th.accentFg
								}
								u.drawIconTintAt(ig, rg.Dp(unit.Dp(12)), (r.Dy()-16)/2, p.icon, 16, iconTint)
								u.drawTextRow(ig, image.Rect(rg.Dp(unit.Dp(38)), 0, r.Dx()-rg.Dp(unit.Dp(8)), r.Dy()), i18n.T(p.label), textOptions{size: 14, color: textCol})
								return layout.Dimensions{Size: r.Size()}
							}, func(ig layout.Context, sz image.Point, c *clickArea) {
								rr := image.Rectangle{Max: sz}
								if active {
									fillRRect(ig, rr, 9, th.accent)
								} else if c.hoverT() > 0.001 {
									fillHoverRRect(ig, rr, 9, hoverA(0x14), c.hoverT())
								}
							})
							if c.clicked && !active {
								u.settingsSwitchPane(p.id)
							}
							return layout.Dimensions{Size: r.Size()}
						})
						y += rowH + gap
					}
					return layout.Dimensions{Size: image.Pt(cw, y+cg.Dp(unit.Dp(4)))}
				})
				return layout.Dimensions{Size: image.Pt(navW, navH)}
			})
			return layout.Dimensions{Size: image.Pt(navW, H)}
		})
		fillRect(gtx, image.Rect(navW, 0, navW+1, H), whiteA(0x16))

		// Pane content
		body := u.settingsPaneBody(u.settingsPane, snap, th)
		contentRect := image.Rect(navW+1, 0, W, H)
		withRect(gtx, contentRect, func(g layout.Context) layout.Dimensions {
			cw, ch := contentRect.Dx(), contentRect.Dy()
			if cw > 0 && ch > 0 {
				u.scrollArea(g, "settings:pane:"+u.settingsPane, func(cg layout.Context) layout.Dimensions {
					return layout.Inset{Top: unit.Dp(6), Bottom: unit.Dp(28), Left: unit.Dp(22), Right: unit.Dp(24)}.Layout(cg, func(ig layout.Context) layout.Dimensions {
						iw := ig.Constraints.Max.X
						if iw <= 0 {
							iw = ig.Constraints.Min.X
						}
						ig.Constraints.Min.X = iw
						return body(ig)
					})
				})
			}
			return layout.Dimensions{Size: image.Pt(cw, ch)}
		})

		if u.settingsGenrePickerOpen {
			u.drawSettingsGenrePickerOverlay(gtx, snap, th, W, H)
		}

		if u.settingsClipboardText != "" {
			txt := u.settingsClipboardText
			u.settingsClipboardText = ""
			gtx.Execute(clipboard.WriteCmd{Type: "text/plain", Data: io.NopCloser(strings.NewReader(txt))})
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) settingsPaneBody(pane string, snap appcore.Snapshot, th uiTheme) layout.Widget {
	switch pane {
	case "servers":
		return u.settingsServersPane(snap, th)
	case "playback":
		return u.settingsPlaybackPane(snap, th)
	case "lyrics":
		return u.settingsLyricsPane(snap, th)
	case "library":
		return u.settingsLibraryPane(snap, th)
	case "home":
		return u.settingsHomePane(snap, th)
	case "downloads":
		return u.settingsDownloadsPane(snap, th)
	case "made":
		return u.settingsMadePane(snap, th)
	case "lastfm":
		return u.settingsLastfmPane(snap, th)
	case "radar":
		return u.settingsRadarPane(snap, th)
	case "appearance":
		return u.settingsAppearancePane(snap, th)
	case "translation":
		return u.settingsTranslationPane(snap, th)
	case "developer":
		return u.settingsDeveloperPane(snap, th)
	case "about":
		return u.settingsAboutPane(snap, th)
	default:
		return u.settingsServersPane(snap, th)
	}
}

func (u *UI) settingsStack(items ...layout.Widget) layout.Widget {
	return u.vstack(14, items...)
}

// settingsVirtualRows lays out fixed-height settings rows (with a pixel gap)
// and culls rows outside the current scroll viewport plus the standard buffer.
// Row widgets are constructed only for visible indices.
func (u *UI) settingsVirtualRows(total int, rowHDP float32, gap int, row func(layout.Context, int) layout.Dimensions) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		if total <= 0 {
			return layout.Dimensions{Size: image.Pt(W, 0)}
		}
		rowH := gtx.Dp(unit.Dp(rowHDP))
		pitch := rowH + gap
		totalH := total*rowH + maxInt(0, total-1)*gap
		start, end := u.cullItems(total, 0, pitch, virtualListBufferRows)
		for i := start; i < end; i++ {
			idx := i
			y := idx * pitch
			withRect(gtx, image.Rect(0, y, W, y+rowH), func(rg layout.Context) layout.Dimensions {
				return row(rg, idx)
			})
		}
		return layout.Dimensions{Size: image.Pt(W, totalH)}
	}
}

// --- 1. Servers ---

func (u *UI) settingsServersPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg

	var listWidget layout.Widget
	if len(cfg.Servers) == 0 {
		listWidget = u.settingsNote(i18n.T("No servers configured yet."), colTextDim)
	} else {
		servers := append([]subsonic.Server(nil), cfg.Servers...)
		listWidget = func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			if W <= 0 {
				W = gtx.Constraints.Min.X
			}
			if W <= 0 {
				W = gtx.Dp(unit.Dp(400))
			}
			gtx.Constraints.Min.X = W
			rowH := gtx.Dp(unit.Dp(54))
			startIdx, endIdx := u.cullItems(len(servers), 0, rowH, virtualListBufferRows)
			for i := startIdx; i < endIdx; i++ {
				server := servers[i]
				y := i * rowH
				withRect(gtx, image.Rect(0, y, W, y+rowH), func(rg layout.Context) layout.Dimensions {
					textRight := W - 156
					if textRight < 100 {
						textRight = W
					}
					u.drawTextRow(rg, image.Rect(6, 6, textRight, 28), appcore.ServerDisplayName(server), textOptions{size: 14, color: colText})
					u.drawTextRow(rg, image.Rect(6, 26, textRight, 46), server.URL+"  /  "+server.Username, textOptions{size: 12, color: colMuted})
					if server.ID == cfg.CurrentServer {
						withRect(rg, image.Rect(W-150, (rowH-32)/2, W-82, (rowH+32)/2), func(g layout.Context) layout.Dimensions {
							layout.Center.Layout(g, func(cg layout.Context) layout.Dimensions {
								return u.drawText(cg, i18n.T("Active"), textOptions{size: 12, color: th.accent, bold: true})
							})
							return layout.Dimensions{Size: image.Pt(68, 32)}
						})
					} else {
						withRect(rg, image.Rect(W-150, (rowH-32)/2, W-82, (rowH+32)/2), func(g layout.Context) layout.Dimensions {
							u.button(g, "settings:servers:use:"+server.ID, buttonSpec{Label: i18n.T("Use"), W: 68, H: 32, Flat: true, TextSize: 13}, th, func() {
								u.core.UseServer(server.ID)
							})
							return layout.Dimensions{Size: image.Pt(68, 32)}
						})
					}
					withRect(rg, image.Rect(W-76, (rowH-32)/2, W-4, (rowH+32)/2), func(g layout.Context) layout.Dimensions {
						u.button(g, "settings:servers:edit:"+server.ID, buttonSpec{Label: i18n.T("Edit"), W: 72, H: 32, Flat: true, TextSize: 13}, th, func() {
							u.serverEditID = server.ID
							u.serverFormNote = ""
							u.fillServerForm(server.ID)
						})
						return layout.Dimensions{Size: image.Pt(72, 32)}
					})
					return layout.Dimensions{Size: image.Pt(W, rowH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(W, len(servers)*rowH)}
		}
	}

	formTitle := i18n.T("Add server")
	if u.serverEditID != "" {
		formTitle = i18n.T("Edit server")
	}
	saveAction := settingsAction{
		Key:  "settings:servers:save",
		Spec: buttonSpec{Label: i18n.T("Save server"), Accent: true},
		OnClick: func() {
			id := u.serverEditID
			name := u.editorText("settings:server:name")
			rawURL := u.editorText("settings:server:url")
			user := u.editorText("settings:server:user")
			pass := u.editorText("settings:server:pass")
			u.serverEditID = ""
			u.serverFormNote = i18n.T("Connecting to server...")
			u.noteAtSave = snap.Note
			u.core.SaveServerAsync(id, name, rawURL, user, pass)
		},
	}
	actions := []settingsAction{saveAction}
	if u.serverEditID != "" {
		actions = append(actions, settingsAction{
			Key:  "settings:servers:cancel",
			Spec: buttonSpec{Label: i18n.T("Cancel"), Flat: true},
			OnClick: func() {
				u.serverEditID = ""
				u.serverFormNote = ""
				u.setEditorText("settings:server:name", "")
				u.setEditorText("settings:server:url", "")
				u.setEditorText("settings:server:user", "")
				u.setEditorText("settings:server:pass", "")
			},
		})
	}

	note := u.serverFormNote
	if note == "" && snap.Note != "" && (strings.Contains(snap.Note, "Server") || strings.Contains(snap.Note, "server") || strings.Contains(snap.Note, "failed") || strings.Contains(snap.Note, "ошиб") || strings.Contains(snap.Note, "сервер")) {
		if snap.Note != appcore.ServerDisplayName(snap.Server) && snap.Note != snap.Server.URL+" / "+snap.Server.Username {
			note = snap.Note
		}
	}
	if u.serverFormNote == i18n.T("Connecting to server...") && snap.Note != u.noteAtSave && !snap.Connecting {
		u.serverFormNote = snap.Note
		note = snap.Note
	}
	formChildren := []layout.Widget{
		u.settingsField("settings:server:name", i18n.T("Server name"), i18n.T("Friendly name"), false, th, nil, nil),
		u.settingsField("settings:server:url", i18n.T("Server URL"), "https://music.example.com", false, th, nil, nil),
		u.settingsField("settings:server:user", i18n.T("Username"), i18n.T("Username"), false, th, nil, nil),
		u.settingsField("settings:server:pass", i18n.T("Password"), i18n.T("Password"), true, th, nil, nil),
		u.settingsActions(th, actions...),
	}
	if note != "" {
		formChildren = append(formChildren, u.settingsNote(i18n.T(note), colMuted))
	}

	return u.settingsStack(
		u.settingsPaneHeading(i18n.T("Servers")),
		u.settingsCard(i18n.T("Saved Servers"), listWidget),
		u.settingsCard(formTitle, formChildren...),
	)
}

// --- 2. Playback ---

func nearestCrossfadeSec(sec int) int {
	options := []int{3, 6, 9, 12}
	best := options[0]
	bestDiff := math.MaxInt32
	for _, o := range options {
		diff := sec - o
		if diff < 0 {
			diff = -diff
		}
		if diff < bestDiff {
			bestDiff = diff
			best = o
		}
	}
	return best
}

func nearestThresholdPercent(v float64) string {
	options := []struct {
		label string
		value float64
	}{
		{"50", 0.5},
		{"75", 0.75},
		{"90", 0.9},
	}
	best := options[0].label
	bestDiff := math.MaxFloat64
	for _, o := range options {
		diff := v - o.value
		if diff < 0 {
			diff = -diff
		}
		if diff < bestDiff {
			bestDiff = diff
			best = o.label
		}
	}
	return best
}

func (u *UI) settingsPlaybackPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg

	qualityCard := u.settingsCard(i18n.T("Streaming Quality"),
		u.settingsSelectRow("settings:playback:quality:low", i18n.T("Low"), i18n.T("128 kbps"), strings.EqualFold(cfg.StreamQuality, "low"), th, func() { u.core.SetStreamQuality("low") }),
		u.settingsSelectRow("settings:playback:quality:medium", i18n.T("Medium"), i18n.T("192 kbps"), strings.EqualFold(cfg.StreamQuality, "medium"), th, func() { u.core.SetStreamQuality("medium") }),
		u.settingsSelectRow("settings:playback:quality:high", i18n.T("High"), i18n.T("320 kbps"), strings.EqualFold(cfg.StreamQuality, "high"), th, func() { u.core.SetStreamQuality("high") }),
		u.settingsSelectRow("settings:playback:quality:lossless", i18n.T("Lossless"), i18n.T("Original"), strings.EqualFold(cfg.StreamQuality, "lossless"), th, func() { u.core.SetStreamQuality("lossless") }),
		u.settingsNote(i18n.T("Higher quality uses more bandwidth."), colMuted),
	)

	crossSec := 0
	if cfg.Crossfade {
		crossSec = nearestCrossfadeSec(cfg.CrossfadeSec)
	}
	crossOptions := []settingsChipOption{
		{Value: "0", Label: i18n.T("Off")},
		{Value: "3", Label: i18n.Tf("%d s", 3)},
		{Value: "6", Label: i18n.Tf("%d s", 6)},
		{Value: "9", Label: i18n.Tf("%d s", 9)},
		{Value: "12", Label: i18n.Tf("%d s", 12)},
	}
	soundChildren := []layout.Widget{
		u.settingsToggleRow("settings:playback:replaygain", i18n.T("ReplayGain"), i18n.T("Every song at the same loudness"), cfg.ReplayGain, th, func(v bool) {
			u.core.SetReplayGain(v)
		}),
		u.settingsChoiceRow(i18n.T("Crossfade"), i18n.T("Smoothly blend one song into the next."), "settings:playback:crossfade", crossOptions, strconv.Itoa(crossSec), th, func(v string) {
			sec, _ := strconv.Atoi(v)
			u.core.SetCrossfadeOption(sec)
		}),
		u.settingsRow(i18n.T("Play/pause fade (ms)"), "", 190, th, func(gtx layout.Context) layout.Dimensions {
			return u.spinControl(gtx, "settings:playback:fade", cfg.FadeMS, 0, 1000, 10, th, true, func(v int) { u.core.SetFadeMS(v) })
		}),
	}
	soundCard := u.settingsCard(i18n.T("Sound"), soundChildren...)

	eqGains := config.EQPresetBands(cfg.EQPreset, cfg.EQCustomBands)
	eqCard := u.settingsCard(i18n.T("Equalizer"),
		u.settingsNote(i18n.T("Five bands from 60 Hz to 14 kHz. Changes apply instantly."), colMuted),
		u.eqPresetGrid(cfg.EQPreset, th, func(preset string) {
			u.core.SetEQPreset(preset)
		}),
		u.eqFaders(eqGains, th, func(index int, gain float64) {
			u.core.PreviewEQBand(index, gain)
		}, func() {
			u.core.CommitEQ()
		}),
	)

	scrobbleChildren := []layout.Widget{
		u.settingsToggleRow("settings:playback:scrobble", i18n.T("Scrobble Plays"), i18n.T("Send the songs you listen to back to your server"), cfg.ScrobbleEnabled, th, func(v bool) {
			u.core.SetScrobbleEnabled(v)
		}),
	}
	if cfg.ScrobbleEnabled {
		thresholdOpts := []settingsChipOption{
			{Value: "50", Label: i18n.T("50%")},
			{Value: "75", Label: i18n.T("75%")},
			{Value: "90", Label: i18n.T("90%")},
		}
		scrobbleChildren = append(scrobbleChildren, u.settingsChoiceRow(i18n.T("Scrobble After"), i18n.T("How much of a song must play before it scrobbles."), "settings:playback:scrobble-after", thresholdOpts, nearestThresholdPercent(cfg.ScrobbleThreshold), th, func(v string) {
			n, _ := strconv.Atoi(v)
			u.core.SetScrobbleThreshold(float64(n) / 100.0)
		}))
	}
	scrobbleCard := u.settingsCard(i18n.T("Scrobble"), scrobbleChildren...)

	return u.settingsStack(
		u.settingsPaneHeading(i18n.T("Playback")),
		qualityCard,
		soundCard,
		eqCard,
		scrobbleCard,
	)
}

// --- 3. Lyrics ---

func (u *UI) settingsLyricsPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg

	karaoke := u.settingsCard(i18n.T("Lyrics"),
		u.settingsToggleRow("settings:lyrics:karaoke", i18n.T("Word-by-Word Lyrics"), i18n.T("Highlight each word as it is sung"), cfg.BetaKaraokeLyrics, th, func(v bool) {
			u.core.SetBetaKaraokeLyrics(v)
		}),
	)

	offsetText := i18n.T("In sync")
	if cfg.LyricsOffset != 0 {
		offsetText = i18n.Tf("%+.1f s", cfg.LyricsOffset)
	}
	timing := u.settingsCard(i18n.T("Lyrics Timing"),
		u.settingsRow(i18n.T("Sync Offset"), i18n.T("Shift lyrics earlier or later by 0.1 s."), 190, th, func(gtx layout.Context) layout.Dimensions {
			ctl := u.settingsOffsetControl(offsetText, "settings:lyrics:offset:minus", "settings:lyrics:offset:plus", th, func() {
				u.core.StepLyricsOffset(-0.1)
			}, func() {
				u.core.StepLyricsOffset(0.1)
			})
			ctl(gtx)
			return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, gtx.Constraints.Max.Y)}
		}),
		u.settingsNote(i18n.T("Use − and + to align lyrics with the music."), colMuted),
	)

	items := []layout.Widget{
		u.settingsPaneHeading(i18n.T("Lyrics")),
		karaoke,
		timing,
	}

	if cfg.BetaFeaturesEnabled {
		addrKey := "settings:lyrics-server:address"
		userKey := "settings:lyrics-server:user"
		passKey := "settings:lyrics-server:pass"
		u.settingsPrefillOnce(addrKey, cfg.LyricsServerAddress)
		u.settingsPrefillOnce(userKey, cfg.LyricsServerUser)

		toggleRow := u.settingsToggleRow("settings:lyrics:server:enabled", i18n.T("Save to the Server"), i18n.T("Store synced lyrics in your File Browser server."), cfg.LyricsServerEnabled, th, func(v bool) {
			addr := strings.TrimSpace(u.editorText(addrKey))
			user := strings.TrimSpace(u.editorText(userKey))
			u.core.SetLyricsServerSettings(v, addr, user, "")
		})
		serverChildren := []layout.Widget{toggleRow}
		if cfg.LyricsServerEnabled {
			saveLyrics := func() {
				addr := strings.TrimSpace(u.editorText(addrKey))
				user := strings.TrimSpace(u.editorText(userKey))
				pass := u.editorText(passKey)
				u.core.SetLyricsServerSettings(cfg.LyricsServerEnabled, addr, user, pass)
			}
			testLabel := i18n.T("Test Sign-In")
			if snap.LyricsServerTesting {
				testLabel = i18n.T("Checking…")
			}
			serverChildren = append(serverChildren,
				u.settingsField(addrKey, i18n.T("File Browser"), "https://music.example.com", false, th, nil, func(v string) { saveLyrics() }),
				u.settingsField(userKey, i18n.T("Username"), i18n.T("Username"), false, th, nil, func(v string) { saveLyrics() }),
				u.settingsField(passKey, i18n.T("Password"), "", true, th, nil, func(v string) { saveLyrics() }),
				u.settingsActions(th,
					settingsAction{Key: "settings:lyrics:server:save", Spec: buttonSpec{Label: i18n.T("Save"), Accent: true}, OnClick: saveLyrics},
					settingsAction{Key: "settings:lyrics:server:test", Spec: buttonSpec{Label: testLabel, Disabled: snap.LyricsServerTesting}, OnClick: func() {
						saveLyrics()
						u.core.TestLyricsServerSignIn()
					}},
				),
			)
			if snap.LyricsServerTesting {
				serverChildren = append(serverChildren, u.settingsNote(i18n.T("Checking…"), colTextDim))
			} else if snap.LyricsServerCheckOK {
				serverChildren = append(serverChildren, u.settingsNote(i18n.T("File Browser accepted the sign-in."), settingsOKColor))
			} else if snap.LyricsServerCheckError != "" {
				serverChildren = append(serverChildren, u.settingsNote(snap.LyricsServerCheckError, settingsWarnColor))
			}
		}
		serverChildren = append(serverChildren, u.settingsNote(i18n.T("Synced lyrics are saved to your File Browser (Navidrome) server, so they are available on all your devices."), colMuted))
		items = append(items, u.settingsCard(i18n.T("Save Synced Lyrics to the Server"), serverChildren...))
	}
	return u.settingsStack(items...)
}

// --- 4. Library ---

func (u *UI) settingsLibraryPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg
	if !u.settingsFoldersRequested && !snap.MusicFoldersLoaded {
		u.settingsFoldersRequested = true
		u.core.EnsureMusicFolders()
	}

	items := []layout.Widget{u.settingsPaneHeading(i18n.T("Library"))}

	if len(snap.MusicFolders) > 1 {
		folders := append([]subsonic.MusicFolder(nil), snap.MusicFolders...)
		allIDs := make([]int, 0, len(folders))
		for _, f := range folders {
			allIDs = append(allIDs, f.ID)
		}
		folderList := u.settingsVirtualRows(len(folders), 46, 10, func(rg layout.Context, idx int) layout.Dimensions {
			folder := folders[idx]
			selected := len(cfg.SelectedMusicFolderIDs) == 0
			if !selected {
				for _, id := range cfg.SelectedMusicFolderIDs {
					if id == folder.ID {
						selected = true
						break
					}
				}
			}
			title := strings.TrimSpace(folder.Name)
			if title == "" {
				title = i18n.Tf("Folder %d", folder.ID)
			}
			onToggle := func(checked bool) {
				ids := append([]int(nil), cfg.SelectedMusicFolderIDs...)
				if len(ids) == 0 {
					ids = append([]int(nil), allIDs...)
				}
				has := false
				for _, id := range ids {
					if id == folder.ID {
						has = true
						break
					}
				}
				if checked && !has {
					ids = append(ids, folder.ID)
				} else if !checked && has {
					filtered := ids[:0]
					for _, id := range ids {
						if id != folder.ID {
							filtered = append(filtered, id)
						}
					}
					ids = filtered
				}
				if len(ids) == 0 {
					return
				}
				if len(ids) == len(allIDs) {
					ids = []int{}
				}
				u.core.SetSelectedMusicFolders(ids)
			}
			rowW := rg.Constraints.Max.X
			d := u.settingsToggleRow(fmt.Sprintf("settings:library:folder:%d", folder.ID), title, "", selected, th, onToggle)(rg)
			if d.Size.X < rowW {
				d.Size.X = rowW
			}
			return d
		})
		children := []layout.Widget{
			folderList,
			u.settingsNote(i18n.T("Choose which music folders from your server Aura Crossplatform should use."), colMuted),
		}
		items = append(items, u.settingsCard(i18n.T("Music Folders"), children...))
	}

	wrappedNote := i18n.T("Your year & month in music. Connect Last.fm above for full history, or it uses this device's play log. When shown on Home, it appears around the end of each period.")
	if snap.LastfmConfigured {
		wrappedNote = i18n.T("Your year & month in music, including your Last.fm scrobbles. When shown on Home, it appears around the end of each period.")
	}
	wrapped := u.settingsCard(i18n.T("Wrapped"),
		u.settingsToggleRow("settings:library:wrapped-home", i18n.T("Show on Home"), i18n.T("Show your year and month in music on the Home screen"), cfg.WrappedShowOnHome, th, func(v bool) {
			u.core.SetWrappedShowOnHome(v)
		}),
		u.settingsNote(wrappedNote, colMuted),
	)
	items = append(items, wrapped)

	scanTitle := i18n.T("Library Scan")
	scanDetail := i18n.T("Scan your server for new and changed music.")
	if snap.Scan.Scanning {
		scanTitle = i18n.T("Scanning…")
		scanDetail = i18n.Tf("%d items scanned", snap.Scan.Count)
	}
	scanChildren := []layout.Widget{
		func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			if W <= 0 {
				W = gtx.Constraints.Min.X
			}
			if W <= 0 {
				W = gtx.Dp(unit.Dp(400))
			}
			gtx.Constraints.Min.X = W
			H := gtx.Dp(unit.Dp(56))
			if snap.Scan.Scanning {
				H += gtx.Dp(unit.Dp(8))
			}
			u.drawTextRow(gtx, image.Rect(0, 0, W, gtx.Dp(unit.Dp(26))), scanTitle, textOptions{size: 15, color: colText, bold: true})
			u.drawTextRow(gtx, image.Rect(0, gtx.Dp(unit.Dp(24)), W, gtx.Dp(unit.Dp(44))), scanDetail, textOptions{size: 12, color: colTextDim})
			if snap.Scan.Scanning {
				u.needsAnimation = true
				barY := gtx.Dp(unit.Dp(48))
				barH := gtx.Dp(unit.Dp(5))
				if barH < 3 {
					barH = 3
				}
				fillRRect(gtx, image.Rect(0, barY, W, barY+barH), barH/2, whiteA(0x22))
				phase := float32(gtx.Now.UnixNano()%1500000000) / 1500000000.0
				frac := 0.35 + 0.30*(1+float32(math.Sin(float64(phase)*2*math.Pi)))/2
				fillRRect(gtx, image.Rect(0, barY, int(float32(W)*frac), barY+barH), barH/2, th.accent)
			}
			return layout.Dimensions{Size: image.Pt(W, H)}
		},
		u.settingsActions(th,
			settingsAction{Key: "settings:library:quick-scan", Spec: buttonSpec{Label: i18n.T("Quick Scan"), Disabled: snap.Scan.Scanning}, OnClick: func() { u.core.RunLibraryScan(false) }},
			settingsAction{Key: "settings:library:full-scan", Spec: buttonSpec{Label: i18n.T("Full Scan"), Accent: true, Disabled: snap.Scan.Scanning}, OnClick: func() { u.core.RunLibraryScan(true) }},
		),
	}
	if snap.Scan.Error != "" {
		scanChildren = append(scanChildren, u.settingsNote(snap.Scan.Error, settingsWarnColor))
	}
	items = append(items, u.settingsCard("", scanChildren...))

	return u.settingsStack(items...)
}

// --- 5. Home ---

func settingsHomeSectionLabel(id string) string {
	switch id {
	case "recentlyPlayed":
		return i18n.T("Recently Played")
	case "recentlyAdded":
		return i18n.T("Recently Added")
	case "frequentlyPlayed":
		return i18n.T("Frequently Played")
	case "randomAlbums":
		return i18n.T("Random Albums")
	case "favoriteSongs":
		return i18n.T("Favorite Songs")
	case "favoriteArtists":
		return i18n.T("Favorite Artists")
	default:
		return id
	}
}

func (u *UI) settingsHomePane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg
	style := strings.ToLower(strings.TrimSpace(cfg.HomeTitleStyle))
	if style == "" {
		style = "server"
	}
	if style == "custom" {
		u.settingsPrefillOnce("settings:home:customTitle", cfg.HomeCustomTitle)
	}

	styleOpts := []settingsChipOption{
		{Value: "server", Label: i18n.T("Server")},
		{Value: "home", Label: i18n.T("Home")},
		{Value: "custom", Label: i18n.T("Custom")},
		{Value: "none", Label: i18n.T("None")},
	}
	homeChildren := []layout.Widget{
		u.settingsChoiceRow(i18n.T("Title"), i18n.T("What appears at the top of your Home screen."), "settings:home:title", styleOpts, style, th, func(v string) {
			u.core.SetHomeTitleStyle(v)
		}),
	}
	if style == "custom" {
		homeChildren = append(homeChildren, u.settingsField("settings:home:customTitle", i18n.T("Your title"), i18n.T("Your title"), false, th, func(v string) {
			u.core.SetHomeCustomTitle(v)
		}, func(v string) {
			u.core.SetHomeCustomTitle(v)
		}))
	}
	homeChildren = append(homeChildren, u.settingsToggleRow("settings:home:stats", i18n.T("Library Stats"), i18n.T("Show song, album and artist counts under the Home title"), cfg.ShowStatsOnHome, th, func(v bool) {
		u.core.SetShowStatsOnHome(v)
	}))
	homeCard := u.settingsCard(i18n.T("Home Screen"), homeChildren...)

	order := cfg.HomeSectionOrder
	if len(order) == 0 {
		order = config.DefaultHomeSectionOrder
	}
	orderCopy := append([]string(nil), order...)
	orderWidget := func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		rowH := gtx.Dp(unit.Dp(40))
		btnW := gtx.Dp(unit.Dp(54))
		btnH := gtx.Dp(unit.Dp(30))
		gap := gtx.Dp(unit.Dp(8))
		y := 0
		for i, id := range orderCopy {
			idx := i
			sectionID := id
			withRect(gtx, image.Rect(0, y, W, y+rowH), func(rg layout.Context) layout.Dimensions {
				u.drawTextRow(rg, image.Rect(4, 0, W-btnW*2-gap-8, rowH), settingsHomeSectionLabel(sectionID), textOptions{size: 14, color: colText})
				by := (rowH - btnH) / 2
				withRect(rg, image.Rect(W-btnW*2-gap, by, W-btnW-gap, by+btnH), func(bg layout.Context) layout.Dimensions {
					u.button(bg, fmt.Sprintf("settings:home:section:%s:up", sectionID), buttonSpec{
						Label: i18n.T("Up"), W: btnW, H: btnH, Flat: true, TextSize: 12, Disabled: idx == 0,
					}, th, func() { u.core.MoveHomeSection(sectionID, -1) })
					return layout.Dimensions{Size: image.Pt(btnW, btnH)}
				})
				withRect(rg, image.Rect(W-btnW, by, W, by+btnH), func(bg layout.Context) layout.Dimensions {
					u.button(bg, fmt.Sprintf("settings:home:section:%s:down", sectionID), buttonSpec{
						Label: i18n.T("Down"), W: btnW, H: btnH, Flat: true, TextSize: 12, Disabled: idx == len(orderCopy)-1,
					}, th, func() { u.core.MoveHomeSection(sectionID, 1) })
					return layout.Dimensions{Size: image.Pt(btnW, btnH)}
				})
				return layout.Dimensions{Size: image.Pt(W, rowH)}
			})
			y += rowH
		}
		return layout.Dimensions{Size: image.Pt(W, y)}
	}
	orderCard := u.settingsCard(i18n.T("Section Order"),
		orderWidget,
		u.settingsActions(th, settingsAction{Key: "settings:home:section:reset", Spec: buttonSpec{Label: i18n.T("Reset to Default"), Flat: true}, OnClick: func() {
			u.core.ResetHomeSectionOrder()
		}}),
		u.settingsNote(i18n.T("Move sections to reorder"), colMuted),
	)

	return u.settingsStack(
		u.settingsPaneHeading(i18n.T("Home")),
		homeCard,
		orderCard,
	)
}

// --- 6. Downloads ---

func (u *UI) settingsDownloadsPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg

	completed := 0
	var storage int64
	for _, job := range snap.Downloads {
		if job.Status == downloads.StatusCompleted {
			completed++
			if job.DoneBytes > 0 {
				storage += job.DoneBytes
			} else {
				storage += job.TotalBytes
			}
		}
	}
	total := len(snap.Downloads)
	if snap.DownloadStats.Total > total {
		total = snap.DownloadStats.Total
	}
	if completed == 0 && snap.DownloadStats.Completed > 0 && len(snap.Downloads) == 0 {
		completed = snap.DownloadStats.Completed
		storage = snap.DownloadStats.DoneBytes
	}
	if storage == 0 && completed > 0 {
		storage = snap.DownloadStats.DoneBytes
	}

	qualityChildren := []layout.Widget{
		u.settingsSubLabel(i18n.T("Download Quality")),
		u.settingsSelectRow("settings:downloads:quality:low", i18n.T("Low"), i18n.T("128 kbps"), strings.EqualFold(cfg.DownloadQuality, "low"), th, func() { u.core.SetDownloadQuality("low") }),
		u.settingsSelectRow("settings:downloads:quality:medium", i18n.T("Medium"), i18n.T("256 kbps"), strings.EqualFold(cfg.DownloadQuality, "medium"), th, func() { u.core.SetDownloadQuality("medium") }),
		u.settingsSelectRow("settings:downloads:quality:high", i18n.T("High"), i18n.T("320 kbps"), strings.EqualFold(cfg.DownloadQuality, "high"), th, func() { u.core.SetDownloadQuality("high") }),
		u.settingsSelectRow("settings:downloads:quality:lossless", i18n.T("Lossless"), i18n.T("Original"), strings.EqualFold(cfg.DownloadQuality, "lossless"), th, func() { u.core.SetDownloadQuality("lossless") }),
		u.settingsToggleRow("settings:downloads:offline", i18n.T("Offline Mode"), i18n.T("Only play downloaded songs"), cfg.OfflineMode, th, func(v bool) {
			u.core.SetOfflineMode(v)
		}),
		u.settingsValueRow(i18n.T("Downloaded Songs"), strconv.Itoa(completed)),
		u.settingsValueRow(i18n.T("Storage Used"), formatBytes(storage)),
	}
	if total > 0 {
		label := i18n.T("Delete All")
		if u.settingsDeleteDownloadsConfirm {
			label = i18n.T("Confirm?")
		}
		qualityChildren = append(qualityChildren, u.settingsActions(th, settingsAction{
			Key: "settings:downloads:delete-all",
			Spec: buttonSpec{
				Label:      label,
				HasBgColor: true,
				BgColor:    settingsDestruct,
				TextSize:   13,
			},
			OnClick: func() {
				if u.settingsDeleteDownloadsConfirm {
					u.settingsDeleteDownloadsConfirm = false
					u.core.DownloadDeleteAll()
				} else {
					u.settingsDeleteDownloadsConfirm = true
				}
			},
		}))
	}
	downloadCard := u.settingsCard(i18n.T("Download Settings"), qualityChildren...)

	cacheChildren := []layout.Widget{
		u.settingsToggleRow("settings:downloads:cache-enabled", i18n.T("Cache Enabled"), i18n.T("Keep covers and audio you have played for faster loading"), cfg.CacheEnabled, th, func(v bool) {
			u.core.SetCacheSettings(v, cfg.CacheMaxSizeMB)
		}),
	}
	if cfg.CacheEnabled {
		maxMB := cfg.CacheMaxSizeMB
		label := i18n.Tf("Max Cache: %.1f GB", float64(maxMB)/1024.0)
		stepControl := func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			H := gtx.Constraints.Max.Y
			btnW := gtx.Dp(unit.Dp(36))
			btnH := gtx.Dp(unit.Dp(30))
			gap := gtx.Dp(unit.Dp(8))
			if W <= 0 {
				W = btnW*2 + gap
			}
			if H <= 0 {
				H = gtx.Dp(unit.Dp(42))
			}
			x0 := W - btnW*2 - gap
			if x0 < 0 {
				x0 = 0
			}
			y := (H - btnH) / 2
			withRect(gtx, image.Rect(x0, y, x0+btnW, y+btnH), func(bg layout.Context) layout.Dimensions {
				u.button(bg, "settings:downloads:cache-minus", buttonSpec{Label: "−", W: btnW, H: btnH, Disabled: maxMB <= 512, TextSize: 15}, th, func() {
					newMB := maxMB - 512
					if newMB < 512 {
						newMB = 512
					}
					u.core.SetCacheSettings(true, newMB)
				})
				return layout.Dimensions{Size: image.Pt(btnW, btnH)}
			})
			withRect(gtx, image.Rect(x0+btnW+gap, y, x0+btnW*2+gap, y+btnH), func(bg layout.Context) layout.Dimensions {
				u.button(bg, "settings:downloads:cache-plus", buttonSpec{Label: "+", W: btnW, H: btnH, Disabled: maxMB >= 8192, TextSize: 15}, th, func() {
					newMB := maxMB + 512
					if newMB > 8192 {
						newMB = 8192
					}
					u.core.SetCacheSettings(true, newMB)
				})
				return layout.Dimensions{Size: image.Pt(btnW, btnH)}
			})
			return layout.Dimensions{Size: image.Pt(W, H)}
		}
		cacheChildren = append(cacheChildren,
			u.settingsRow(label, "", 84, th, stepControl),
			u.settingsValueRow(i18n.T("Audio Cache"), formatBytes(snap.CacheBytes)),
		)
		clearLabel := i18n.T("Clear")
		if u.settingsClearCacheConfirm {
			clearLabel = i18n.T("Confirm?")
		}
		cacheChildren = append(cacheChildren, u.settingsRow(i18n.T("Clear Cache"), "", 100, th, func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			H := gtx.Constraints.Max.Y
			btnW := gtx.Dp(unit.Dp(92))
			btnH := gtx.Dp(unit.Dp(30))
			if W <= 0 {
				W = btnW
			}
			if btnW > W {
				btnW = W
			}
			y := (H - btnH) / 2
			withRect(gtx, image.Rect(W-btnW, y, W, y+btnH), func(bg layout.Context) layout.Dimensions {
				u.button(bg, "settings:downloads:clear-cache", buttonSpec{
					Label:    clearLabel,
					W:        btnW,
					H:        btnH,
					Accent:   u.settingsClearCacheConfirm,
					Flat:     !u.settingsClearCacheConfirm,
					TextSize: 13,
				}, th, func() {
					if u.settingsClearCacheConfirm {
						u.settingsClearCacheConfirm = false
						u.core.ClearCache()
						u.settingsCacheCleared = true
					} else {
						u.settingsClearCacheConfirm = true
					}
				})
				return layout.Dimensions{Size: image.Pt(btnW, btnH)}
			})
			return layout.Dimensions{Size: image.Pt(W, H)}
		}))
		if u.settingsCacheCleared {
			cacheChildren = append(cacheChildren, u.settingsNote(i18n.T("Cache cleared."), settingsOKColor))
		}
	}
	cacheChildren = append(cacheChildren, u.settingsNote(i18n.T("Your downloads are not touched when you clear the cache."), colMuted))
	cacheCard := u.settingsCard(i18n.T("Storage & Cache"), cacheChildren...)

	return u.settingsStack(
		u.settingsPaneHeading(i18n.T("Downloads")),
		downloadCard,
		cacheCard,
	)
}

// --- 7. Made For You ---

func settingsContainsString(list []string, v string) bool {
	for _, item := range list {
		if item == v {
			return true
		}
	}
	return false
}

func (u *UI) settingsMadePane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg
	if !u.settingsGenresRequested && !snap.GenresLoaded {
		u.settingsGenresRequested = true
		u.core.EnsureGenres()
	}
	mp := cfg.MixPreferences
	setMP := func(next config.MixPreferences) {
		u.core.SetMixPreferences(next)
	}

	toggleRows := []layout.Widget{
		u.settingsToggleRow("settings:made:time-of-day", i18n.T("Time of Day Mix"), "", mp.TimeOfDay, th, func(v bool) {
			next := mp
			next.TimeOfDay = v
			setMP(next)
		}),
		u.settingsToggleRow("settings:made:chill", i18n.T("Chill Mix"), "", mp.MoodChill, th, func(v bool) {
			next := mp
			next.MoodChill = v
			setMP(next)
		}),
		u.settingsToggleRow("settings:made:focus", i18n.T("Focus Mix"), "", mp.MoodFocus, th, func(v bool) {
			next := mp
			next.MoodFocus = v
			setMP(next)
		}),
		u.settingsToggleRow("settings:made:feel-good", i18n.T("Feel Good Mix"), "", mp.MoodFeelGood, th, func(v bool) {
			next := mp
			next.MoodFeelGood = v
			setMP(next)
		}),
		u.settingsToggleRow("settings:made:energy", i18n.T("Energy Mix"), "", mp.MoodEnergy, th, func(v bool) {
			next := mp
			next.MoodEnergy = v
			setMP(next)
		}),
		u.settingsToggleRow("settings:made:genre-mixes", i18n.T("Genre Mixes"), "", mp.GenreMixes, th, func(v bool) {
			next := mp
			next.GenreMixes = v
			setMP(next)
		}),
		u.settingsToggleRow("settings:made:discover", i18n.T("New Discoveries"), "", mp.Discover, th, func(v bool) {
			next := mp
			next.Discover = v
			setMP(next)
		}),
		u.settingsNote(i18n.T("The time of day mix follows the hour: morning, afternoon, evening or late night."), colMuted),
	}
	items := []layout.Widget{
		u.settingsPaneHeading(i18n.T("Made For You")),
		u.settingsCard(i18n.T("Mixes"), toggleRows...),
	}

	if mp.GenreMixes {
		automatic := u.settingsCheckRow("settings:made:genres:automatic", i18n.T("Automatic"), i18n.T("Use the four genres you play and like most"), len(mp.Genres) == 0, th, func() {
			next := mp
			next.Genres = nil
			setMP(next)
		})
		genres := make([]subsonic.GenreEntry, 0, len(snap.Genres))
		for _, g := range snap.Genres {
			if g.SongCount >= 8 && strings.TrimSpace(g.Value) != "" {
				genres = append(genres, g)
			}
		}
		sort.SliceStable(genres, func(i, j int) bool {
			if genres[i].SongCount != genres[j].SongCount {
				return genres[i].SongCount > genres[j].SongCount
			}
			return strings.ToLower(genres[i].Value) < strings.ToLower(genres[j].Value)
		})
		genreRows := 0
		if len(genres) > 0 {
			genreRows = len(genres) + 1
		}
		genreChildren := []layout.Widget{}
		if genreRows == 0 {
			genreChildren = append(genreChildren, automatic, u.settingsNote(i18n.T("No genres with enough songs yet."), colTextDim))
		} else {
			genreList := u.settingsVirtualRows(genreRows, 52, 10, func(rg layout.Context, idx int) layout.Dimensions {
				if idx == 0 {
					return automatic(rg)
				}
				genre := genres[idx-1]
				value := strings.TrimSpace(genre.Value)
				detail := ""
				if genre.SongCount > 0 {
					detail = i18n.NSongs(genre.SongCount)
				}
				checked := settingsContainsString(mp.Genres, value)
				return u.settingsCheckRow(fmt.Sprintf("settings:made:genre:%s", value), value, detail, checked, th, func() {
					next := mp
					if checked {
						out := make([]string, 0, len(next.Genres))
						for _, gv := range next.Genres {
							if gv != value {
								out = append(out, gv)
							}
						}
						next.Genres = out
					} else {
						if !settingsContainsString(next.Genres, value) {
							next.Genres = append(append([]string(nil), next.Genres...), value)
						}
					}
					if len(next.Genres) == 0 {
						next.Genres = nil
					}
					setMP(next)
				})(rg)
			})
			genreChildren = append(genreChildren, genreList)
		}
		genreChildren = append(genreChildren, u.settingsNote(i18n.T("Automatic makes a mix for each of the four genres you play and like most. Tick genres to choose them yourself."), colMuted))
		items = append(items, u.settingsCard(i18n.T("Genres"), genreChildren...))
	}

	excludedChildren := []layout.Widget{}
	if len(mp.ExcludedGenres) == 0 {
		excludedChildren = append(excludedChildren, u.settingsNote(i18n.T("No genres are left out."), colTextDim))
	} else {
		for _, genre := range append([]string(nil), mp.ExcludedGenres...) {
			g := genre
			excludedChildren = append(excludedChildren, u.settingsRow(g, "", 92, th, func(gtx layout.Context) layout.Dimensions {
				W := gtx.Constraints.Max.X
				H := gtx.Constraints.Max.Y
				btnW := gtx.Dp(unit.Dp(84))
				btnH := gtx.Dp(unit.Dp(30))
				if W <= 0 {
					W = btnW
				}
				if btnW > W {
					btnW = W
				}
				y := (H - btnH) / 2
				withRect(gtx, image.Rect(W-btnW, y, W, y+btnH), func(bg layout.Context) layout.Dimensions {
					u.button(bg, fmt.Sprintf("settings:made:exclude:remove:%s", g), buttonSpec{Label: i18n.T("Remove"), W: btnW, H: btnH, Flat: true, TextSize: 12}, th, func() {
						next := mp
						out := make([]string, 0, len(next.ExcludedGenres))
						for _, ex := range next.ExcludedGenres {
							if ex != g {
								out = append(out, ex)
							}
						}
						next.ExcludedGenres = out
						setMP(next)
					})
					return layout.Dimensions{Size: image.Pt(btnW, btnH)}
				})
				return layout.Dimensions{Size: image.Pt(W, H)}
			}))
		}
	}
	excludedChildren = append(excludedChildren,
		u.settingsRow(i18n.T("Leave Out a Genre"), "", 48, th, func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			H := gtx.Constraints.Max.Y
			btnW := gtx.Dp(unit.Dp(34))
			btnH := gtx.Dp(unit.Dp(30))
			if W <= 0 {
				W = btnW
			}
			if btnW > W {
				btnW = W
			}
			y := (H - btnH) / 2
			withRect(gtx, image.Rect(W-btnW, y, W, y+btnH), func(bg layout.Context) layout.Dimensions {
				u.button(bg, "settings:made:exclude:add", buttonSpec{Label: "+", W: btnW, H: btnH, TextSize: 16}, th, func() {
					u.settingsGenrePickerOpen = true
				})
				return layout.Dimensions{Size: image.Pt(btnW, btnH)}
			})
			return layout.Dimensions{Size: image.Pt(W, H)}
		}),
		u.settingsNote(i18n.T("Songs in these genres never play in a mix."), colMuted),
	)
	items = append(items, u.settingsCard(i18n.T("Left Out of Mixes"), excludedChildren...))

	lengthSel := "50"
	if mp.Length == 25 || mp.Length == 50 || mp.Length == 100 {
		lengthSel = strconv.Itoa(mp.Length)
	} else {
		best := 50
		bestDiff := math.MaxInt32
		for _, cand := range []int{25, 50, 100} {
			d := mp.Length - cand
			if d < 0 {
				d = -d
			}
			if d < bestDiff {
				bestDiff = d
				best = cand
			}
		}
		lengthSel = strconv.Itoa(best)
	}
	lengthOpts := []settingsChipOption{
		{Value: "25", Label: "25"},
		{Value: "50", Label: "50"},
		{Value: "100", Label: "100"},
	}
	makeChildren := []layout.Widget{
		u.settingsChoiceRow(i18n.T("Songs per Mix"), "", "settings:made:length", lengthOpts, lengthSel, th, func(v string) {
			n, _ := strconv.Atoi(v)
			next := mp
			next.Length = n
			setMP(next)
		}),
		u.settingsActions(th, settingsAction{
			Key: "settings:made:regenerate",
			Spec: buttonSpec{
				Label:    i18n.T("Make New Mixes Now"),
				Icon:     "repeat",
				IconSize: 15,
				Accent:   true,
			},
			OnClick: func() { u.core.RegenerateMixes() },
		}),
		u.settingsNote(i18n.T("Mixes are made again every eight hours, and when the time of day changes."), colMuted),
	}
	items = append(items, u.settingsCard(i18n.T("Make New Mixes"), makeChildren...))

	return u.settingsStack(items...)
}

func (u *UI) drawSettingsGenrePickerOverlay(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	fillRect(gtx, image.Rect(0, 0, W, H), color.NRGBA{A: 0x99})
	_, c := u.clickable(gtx, "settings:made:genre-picker:backdrop", func(g layout.Context) layout.Dimensions {
		return layout.Dimensions{Size: image.Pt(W, H)}
	}, nil)
	if c.clicked {
		u.settingsGenrePickerOpen = false
		return
	}
	pw := gtx.Dp(unit.Dp(420))
	if pw > W-gtx.Dp(unit.Dp(24)) {
		pw = W - gtx.Dp(unit.Dp(24))
	}
	ph := gtx.Dp(unit.Dp(420))
	if ph > H-gtx.Dp(unit.Dp(24)) {
		ph = H - gtx.Dp(unit.Dp(24))
	}
	if pw < 80 {
		pw = W
	}
	if ph < 80 {
		ph = H
	}
	x := (W - pw) / 2
	y := (H - ph) / 2
	rect := image.Rect(x, y, x+pw, y+ph)
	u.modalPanel(gtx, "settings:made:genre-picker:panel", rect, func(pg layout.Context) {
		size := rect.Size()
		pad := pg.Dp(unit.Dp(20))
		u.drawTextRow(pg, image.Rect(pad, pad, size.X-pad, pad+pg.Dp(unit.Dp(28))), i18n.T("Choose a Genre"), textOptions{size: 18, color: colText, bold: true})
		closeW := pg.Dp(unit.Dp(28))
		withRect(pg, image.Rect(size.X-pad-closeW, pad-pg.Dp(unit.Dp(2)), size.X-pad, pad-pg.Dp(unit.Dp(2))+closeW), func(bg layout.Context) layout.Dimensions {
			u.button(bg, "settings:made:genre-picker:close", buttonSpec{Icon: "close", IconSize: 14, W: closeW, H: closeW, Flat: true}, th, func() {
				u.settingsGenrePickerOpen = false
			})
			return layout.Dimensions{Size: image.Pt(closeW, closeW)}
		})
		listTop := pad + pg.Dp(unit.Dp(40))
		listH := size.Y - pad - listTop
		if listH < pg.Dp(unit.Dp(60)) {
			listH = pg.Dp(unit.Dp(60))
		}
		excluded := map[string]bool{}
		for _, ex := range snap.Cfg.MixPreferences.ExcludedGenres {
			excluded[ex] = true
		}
		seen := map[string]bool{}
		var available []string
		for _, g := range snap.Genres {
			v := strings.TrimSpace(g.Value)
			if v == "" || excluded[v] || seen[v] {
				continue
			}
			seen[v] = true
			available = append(available, v)
		}
		sort.SliceStable(available, func(i, j int) bool {
			return strings.ToLower(available[i]) < strings.ToLower(available[j])
		})
		lw := size.X - 2*pad
		withRect(pg, image.Rect(pad, listTop, pad+lw, listTop+listH), func(lg layout.Context) layout.Dimensions {
			rowH := lg.Dp(unit.Dp(38))
			u.virtualScrollArea(lg, "settings:made:genre-picker:scroll",
				func(contentW, viewportH int) int {
					if contentW <= 0 {
						contentW = lw
					}
					if len(available) == 0 {
						return lg.Dp(unit.Dp(40))
					}
					return len(available) * rowH
				},
				func(cg layout.Context, off, contentW, viewportH int) {
					cw := contentW
					if cw <= 0 {
						cw = lw
					}
					if len(available) == 0 {
						u.drawTextFlow(cg, 6, 8, cw-12, i18n.T("No genres available to leave out."), textOptions{size: 13, color: colTextDim, wrapWords: true})
						return
					}
					startIdx, endIdx := u.cullItems(len(available), 0, rowH, virtualListBufferRows)
					for idx := startIdx; idx < endIdx; idx++ {
						value := available[idx]
						v := value
						yy := idx * rowH
						r := image.Rect(0, yy, cw, yy+rowH)
						withRect(cg, r, func(rg layout.Context) layout.Dimensions {
							_, cc := u.clickable(rg, fmt.Sprintf("settings:made:genre-picker:item:%s", v), func(ig layout.Context) layout.Dimensions {
								u.drawTextRow(ig, image.Rect(10, 0, r.Dx()-10, r.Dy()), v, textOptions{size: 14, color: colText})
								return layout.Dimensions{Size: r.Size()}
							}, func(ig layout.Context, sz image.Point, c *clickArea) {
								fillHoverRRect(ig, image.Rectangle{Max: sz}, 8, hoverA(0x0C), c.hoverT())
							})
							if cc.clicked {
								next := snap.Cfg.MixPreferences
								next.ExcludedGenres = append(append([]string(nil), next.ExcludedGenres...), v)
								u.core.SetMixPreferences(next)
								u.settingsGenrePickerOpen = false
							}
							return layout.Dimensions{Size: r.Size()}
						})
					}
				})
			return layout.Dimensions{Size: image.Pt(lw, listH)}
		})
	})
}

// --- 8. Last.fm ---

func (u *UI) settingsLastfmPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg
	u.settingsPrefillOnce("settings:lastfm:user", cfg.LastfmUsername)
	if u.settingsLastfmPending && !snap.LastfmConnecting {
		u.settingsLastfmPending = false
		if snap.LastfmConfigured && snap.LastfmError == "" {
			u.settingsLastfmEditing = false
			u.setEditorText("settings:lastfm:key", "")
		}
	}

	if snap.LastfmConfigured && !u.settingsLastfmEditing {
		children := []layout.Widget{
			func(gtx layout.Context) layout.Dimensions {
				W := gtx.Constraints.Max.X
				if W <= 0 {
					W = gtx.Constraints.Min.X
				}
				if W <= 0 {
					W = gtx.Dp(unit.Dp(400))
				}
				gtx.Constraints.Min.X = W
				H := gtx.Dp(unit.Dp(52))
				username := strings.TrimSpace(cfg.LastfmUsername)
				if username == "" {
					username = i18n.T("Last.fm")
				}
				u.drawTextRow(gtx, image.Rect(0, gtx.Dp(unit.Dp(2)), W, gtx.Dp(unit.Dp(28))), username, textOptions{size: 16, color: colText, bold: true})
				detail := i18n.T("Connected — powers your Wrapped")
				if snap.LastfmScrobbles > 0 {
					detail = i18n.Tf("%d scrobbles", snap.LastfmScrobbles)
				}
				u.drawTextRow(gtx, image.Rect(0, gtx.Dp(unit.Dp(26)), W, gtx.Dp(unit.Dp(48))), detail, textOptions{size: 12, color: colTextDim})
				return layout.Dimensions{Size: image.Pt(W, H)}
			},
			u.settingsActions(th,
				settingsAction{Key: "settings:lastfm:change", Spec: buttonSpec{Label: i18n.T("Change"), Flat: true}, OnClick: func() {
					u.settingsLastfmEditing = true
					u.setEditorText("settings:lastfm:user", cfg.LastfmUsername)
					u.setEditorText("settings:lastfm:key", "")
				}},
				settingsAction{Key: "settings:lastfm:disconnect", Spec: buttonSpec{Label: i18n.T("Disconnect")}, OnClick: func() {
					u.settingsLastfmEditing = false
					u.settingsLastfmPending = false
					u.setEditorText("settings:lastfm:key", "")
					u.core.DisconnectLastfm()
				}},
			),
		}
		return u.settingsStack(
			u.settingsPaneHeading(i18n.T("Last.fm")),
			u.settingsCard(i18n.T("Last.fm"), children...),
		)
	}

	keyHint := i18n.T("API Key")
	if snap.LastfmConfigured {
		keyHint = i18n.T("Keep the saved key")
	}
	connectLabel := i18n.T("Connect")
	if snap.LastfmConnecting {
		connectLabel = i18n.T("Checking…")
	}
	actions := []settingsAction{
		settingsAction{
			Key: "settings:lastfm:connect",
			Spec: buttonSpec{
				Label:    connectLabel,
				Accent:   true,
				Disabled: strings.TrimSpace(u.editorText("settings:lastfm:user")) == "" || snap.LastfmConnecting,
			},
			OnClick: func() {
				u.settingsLastfmPending = true
				u.core.ConnectLastfm(strings.TrimSpace(u.editorText("settings:lastfm:user")), strings.TrimSpace(u.editorText("settings:lastfm:key")))
			},
		},
		settingsAction{Key: "settings:lastfm:api-link", Spec: buttonSpec{Label: i18n.T("last.fm/api/account/create"), Flat: true, TextSize: 12}, OnClick: func() {
			_ = u.core.OpenURL("https://www.last.fm/api/account/create")
		}},
	}
	if u.settingsLastfmEditing {
		actions = append(actions, settingsAction{Key: "settings:lastfm:cancel", Spec: buttonSpec{Label: i18n.T("Cancel"), Flat: true}, OnClick: func() {
			u.settingsLastfmEditing = false
			u.settingsLastfmPending = false
			u.setEditorText("settings:lastfm:key", "")
			u.setEditorText("settings:lastfm:user", cfg.LastfmUsername)
		}})
	}
	formChildren := []layout.Widget{
		u.settingsField("settings:lastfm:user", i18n.T("Username"), i18n.T("Username"), false, th, nil, nil),
		u.settingsField("settings:lastfm:key", i18n.T("API Key"), keyHint, true, th, nil, nil),
	}
	if snap.LastfmError != "" {
		formChildren = append(formChildren, u.settingsNote(snap.LastfmError, settingsWarnColor))
	}
	formChildren = append(formChildren,
		u.settingsActions(th, actions...),
		u.settingsNote(i18n.T("Both fields are required: the API key identifies the app, the username says whose scrobbles to read. Create a free API key at last.fm/api/account/create."), colMuted),
	)
	return u.settingsStack(
		u.settingsPaneHeading(i18n.T("Last.fm")),
		u.settingsCard(i18n.T("Last.fm"), formChildren...),
	)
}

// --- 9. Release Radar ---

func (u *UI) settingsRadarPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg
	cards := []layout.Widget{
		u.settingsPaneHeading(i18n.T("Release Radar")),
		u.settingsCard(i18n.T("Release Radar"),
			u.settingsToggleRow("settings:radar:on-home", i18n.T("Show Radar on Home"), "", cfg.RadarEnabled, th, func(v bool) {
				u.core.SetRadarEnabled(v)
			}),
			u.settingsNote(i18n.T("New releases from the artists you play most, found in Deezer's public catalogue. Only artist names are sent."), colMuted),
		),
	}
	if len(snap.Radar.Unfollowed) > 0 {
		children := []layout.Widget{
			u.settingsNote(i18n.T("Their new releases come back to the radar at its next daily pass."), colMuted),
		}
		for i, a := range snap.Radar.Unfollowed {
			idx := i
			artist := a
			children = append(children, func(gtx layout.Context) layout.Dimensions {
				W := gtx.Constraints.Max.X
				if W <= 0 {
					W = gtx.Constraints.Min.X
				}
				if W <= 0 {
					W = gtx.Dp(unit.Dp(360))
				}
				gtx.Constraints.Min.X = W
				H := gtx.Dp(unit.Dp(36))
				name := strings.TrimSpace(artist.Name)
				if name == "" {
					name = i18n.T("Unknown artist")
				}
				btnW := gtx.Dp(unit.Dp(96))
				u.drawTextRow(gtx, image.Rect(0, 0, maxInt(40, W-btnW-gtx.Dp(unit.Dp(10))), H), name, textOptions{size: 14, color: colText})
				withRect(gtx, image.Rect(W-btnW, 0, W, H), func(bg layout.Context) layout.Dimensions {
					u.button(bg, fmt.Sprintf("settings:radar:follow:%d", idx), buttonSpec{Label: i18n.T("Follow"), W: btnW, H: H, Flat: true, TextSize: 13}, th, func() {
						u.core.FollowRadarArtist(artist)
					})
					return layout.Dimensions{Size: image.Pt(btnW, H)}
				})
				return layout.Dimensions{Size: image.Pt(W, H)}
			})
		}
		cards = append(cards, u.settingsCard(i18n.T("Unfollowed Artists"), children...))
	}
	return u.settingsStack(cards...)
}

// --- 10. Appearance ---

type settingsAccentPreset struct {
	Name string
	Hex  string
}

var settingsAccentPresets = []settingsAccentPreset{
	{Name: "Pink", Hex: "#FF2E54"},
	{Name: "Red", Hex: "#FF453A"},
	{Name: "Orange", Hex: "#FF8A3D"},
	{Name: "Yellow", Hex: "#FFC84A"},
	{Name: "Green", Hex: "#35C77A"},
	{Name: "Teal", Hex: "#2FD6C3"},
	{Name: "Blue", Hex: "#2FB8FF"},
	{Name: "Indigo", Hex: "#8B6CFF"},
	{Name: "Purple", Hex: "#E85DD8"},
}

func (u *UI) settingsAppearancePane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg

	accentWidget := func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		sz := gtx.Dp(unit.Dp(38))
		gap := gtx.Dp(unit.Dp(10))
		rowGap := gtx.Dp(unit.Dp(10))
		x, y := 0, 0
		for i, preset := range settingsAccentPresets {
			p := preset
			idx := i
			if x > 0 && x+sz > W {
				x = 0
				y += sz + rowGap
			}
			active := strings.EqualFold(cfg.Accent, p.Hex)
			swatch := parseHexColor(p.Hex)
			withRect(gtx, image.Rect(x, y, x+sz, y+sz), func(cg layout.Context) layout.Dimensions {
				_, c := u.clickable(cg, fmt.Sprintf("settings:appearance:accent:%d", idx), func(ig layout.Context) layout.Dimensions {
					return layout.Dimensions{Size: image.Pt(sz, sz)}
				}, func(ig layout.Context, size image.Point, c *clickArea) {
					inner := image.Rect(4, 4, size.X-4, size.Y-4)
					fillRRect(ig, inner, inner.Dx()/2, swatch)
					if active {
						strokeRRect(ig, image.Rect(1, 1, size.X-1, size.Y-1), size.X/2-1, 2, colText)
					} else if t := c.hoverT(); t > 0.001 {
						strokeRRect(ig, image.Rect(2, 2, size.X-2, size.Y-2), size.X/2-2, 1.5, fadeAlpha(surfaceA(0x66), t))
					}
					// subtle inner highlight
					strokeRRect(ig, image.Rect(5, 5, size.X-5, size.Y-5), inner.Dx()/2, 1, whiteA(0x24))
				})
				if c.clicked {
					u.core.ApplyAccent(p.Hex)
				}
				return layout.Dimensions{Size: image.Pt(sz, sz)}
			})
			x += sz + gap
		}
		totalH := 0
		if len(settingsAccentPresets) > 0 {
			totalH = y + sz
		}
		return layout.Dimensions{Size: image.Pt(W, totalH)}
	}

	themeOpts := []settingsChipOption{
		{Value: "system", Label: i18n.T("System")},
		{Value: "light", Label: i18n.T("Light")},
		{Value: "dark", Label: i18n.T("Dark")},
	}
	coverOpts := []settingsChipOption{
		{Value: "small", Label: i18n.T("Small")},
		{Value: "medium", Label: i18n.T("Medium")},
		{Value: "large", Label: i18n.T("Large")},
	}
	appearanceCard := u.settingsCard(i18n.T("Appearance"),
		u.settingsChoiceRow(i18n.T("Theme"), "", "settings:appearance:theme", themeOpts, strings.ToLower(strings.TrimSpace(cfg.Appearance)), th, func(v string) {
			u.core.SetAppearance(v)
		}),
		u.settingsChoiceRow(i18n.T("Cover Size"), "", "settings:appearance:cover-size", coverOpts, strings.ToLower(strings.TrimSpace(cfg.CoverSize)), th, func(v string) {
			u.core.SetCoverSize(v)
		}),
	)

	return u.settingsStack(
		u.settingsPaneHeading(i18n.T("Appearance")),
		u.settingsCard(i18n.T("Accent"),
			accentWidget,
			u.settingsNote(i18n.T("Choose an accent colour for buttons, highlights and the background glow."), colMuted),
		),
		appearanceCard,
	)
}

// --- 11. Lyrics Translation ---

func (u *UI) settingsTranslationPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	items := []layout.Widget{
		u.settingsPaneHeading(i18n.T("Every Line, Understood")),
		u.settingsNote(i18n.T("Aura Crossplatform can translate any song into your language with Google Gemini, line by line, right beside the lyrics."), colTextDim),
	}

	if !snap.GeminiConfigured {
		saveLabel := i18n.T("Save the Key")
		connectChildren := []layout.Widget{
			u.settingsStepHeader("1", i18n.T("Get a free API key"), th),
			u.settingsActions(th, settingsAction{
				Key:  "settings:translation:open-ai-studio",
				Spec: buttonSpec{Label: i18n.T("Open Google AI Studio"), Icon: "chevron-right", Flat: true},
				OnClick: func() {
					_ = u.core.OpenURL("https://aistudio.google.com/apikey")
				},
			}),
			u.settingsStepHeader("2", i18n.T("Copy the key"), th),
			u.settingsNote(i18n.T("Sign in, click Create API key, then copy it."), colTextDim),
			u.settingsStepHeader("3", i18n.T("Paste the key"), th),
			u.settingsField("settings:gemini:key", i18n.T("Paste the key"), i18n.T("Paste the key"), true, th, nil, nil),
			u.settingsActions(th, settingsAction{
				Key: "settings:translation:save-key",
				Spec: buttonSpec{
					Label:    saveLabel,
					Accent:   true,
					Disabled: strings.TrimSpace(u.editorText("settings:gemini:key")) == "" || snap.GeminiChecking,
				},
				OnClick: func() {
					key := strings.TrimSpace(u.editorText("settings:gemini:key"))
					if key == "" {
						return
					}
					u.core.SetGeminiKey(key)
					u.setEditorText("settings:gemini:key", "")
					u.core.CheckGeminiKey()
				},
			}),
		}
		if snap.GeminiChecking {
			connectChildren = append(connectChildren, u.settingsNote(i18n.T("Checking…"), colTextDim))
		} else if snap.GeminiCheckError != "" {
			connectChildren = append(connectChildren, u.settingsNote(snap.GeminiCheckError, settingsWarnColor))
		}
		connectChildren = append(connectChildren, u.settingsNote(i18n.T("All you need is a Google account. The key is kept in your system's secure storage."), colMuted))
		items = append(items, u.settingsCard(i18n.T("Connect Gemini"), connectChildren...))
	} else {
		var statusWidget layout.Widget
		if snap.GeminiChecking {
			statusWidget = u.settingsNote(i18n.T("Checking…"), colTextDim)
		} else if snap.GeminiCheckOK {
			statusWidget = u.settingsNote(i18n.T("Ready: lyrics will be translated"), settingsOKColor)
		} else if snap.GeminiCheckError != "" {
			statusWidget = u.settingsNote(snap.GeminiCheckError, settingsWarnColor)
		} else {
			statusWidget = u.settingsNote(i18n.T("Key saved"), colTextDim)
		}
		checkLabel := i18n.T("Check the Key")
		if snap.GeminiChecking {
			checkLabel = i18n.T("Checking…")
		}
		geminiChildren := []layout.Widget{
			statusWidget,
			u.settingsActions(th,
				settingsAction{Key: "settings:translation:check-key", Spec: buttonSpec{Label: checkLabel, Disabled: snap.GeminiChecking}, OnClick: func() {
					u.core.CheckGeminiKey()
				}},
				settingsAction{Key: "settings:translation:remove-key", Spec: buttonSpec{Label: i18n.T("Remove the Key")}, OnClick: func() {
					u.setEditorText("settings:gemini:key", "")
					u.core.RemoveGeminiKey()
				}},
			),
			u.settingsNote(i18n.T("Press the translate button beside the lyrics to translate a song."), colMuted),
		}
		items = append(items, u.settingsCard(i18n.T("Gemini"), geminiChildren...))
	}

	langName := "English"
	if i18n.Lang() == "ru" {
		langName = "Русский"
	}
	languageValue := i18n.T("System language") + " · " + langName
	items = append(items,
		u.settingsCard(i18n.T("Translated Into"),
			u.settingsValueRow(i18n.T("Language"), languageValue),
			u.settingsNote(i18n.T("Songs already in it aren't translated."), colMuted),
		),
		u.settingsCard(i18n.T("Privacy"),
			u.settingsBullet(i18n.T("Only lyrics you translate go to Google, with the song title and artist.")),
			u.settingsBullet(i18n.T("A song translated once is kept and comes back offline.")),
			u.settingsBullet(i18n.T("The key stays in your system keychain or secrets store.")),
			u.settingsNote(i18n.T("Gemini's free tier is enough for personal listening."), colMuted),
		),
	)
	return u.settingsStack(items...)
}

// --- 12. Developer ---

func (u *UI) drawMonoText(gtx layout.Context, txt string, size unit.Sp, col color.NRGBA, maxLines int) layout.Dimensions {
	macro := op.Record(gtx.Ops)
	paint.ColorOp{Color: col}.Add(gtx.Ops)
	mat := macro.Stop()
	lbl := widget.Label{
		MaxLines:   maxLines,
		Truncator:  "…",
		WrapPolicy: text.WrapWords,
		Alignment:  text.Start,
	}
	return lbl.Layout(gtx, u.shaper, font.Font{Typeface: "Go Mono", Weight: font.Normal}, size, txt, mat)
}

func (u *UI) settingsLogLine(entry appcore.LogEntry) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		timeW := gtx.Dp(unit.Dp(66))
		tg := gtx
		tg.Constraints = layout.Constraints{Min: image.Pt(timeW, 0), Max: image.Pt(timeW, 1<<18)}
		td := u.drawMonoText(tg, entry.Time.Format("15:04:05"), 11, colMuted, 1)
		gap := gtx.Dp(unit.Dp(8))
		mw := W - timeW - gap
		if mw < 40 {
			mw = 40
		}
		mg := gtx
		mg.Constraints = layout.Constraints{Min: image.Pt(mw, 0), Max: image.Pt(mw, 1<<18)}
		tr := op.Offset(image.Pt(timeW+gap, 0)).Push(gtx.Ops)
		md := u.drawMonoText(mg, entry.Message, 11, colTextDim, 6)
		tr.Pop()
		h := maxInt(td.Size.Y, md.Size.Y)
		if h <= 0 {
			h = gtx.Dp(unit.Dp(16))
		}
		return layout.Dimensions{Size: image.Pt(W, h)}
	}
}

func (u *UI) measureMonoHeight(gtx layout.Context, txt string, width int, maxLines int) int {
	u.measureOps.Reset()
	cg := gtx
	cg.Ops = &u.measureOps
	if width < 20 {
		width = 20
	}
	cg.Constraints = layout.Constraints{Min: image.Pt(width, 0), Max: image.Pt(width, 1<<18)}
	d := u.drawMonoText(cg, txt, 11, colTextDim, maxLines)
	return d.Size.Y
}

// settingsLogList draws only the log rows intersecting the current scrolling
// viewport (plus the standard buffer). Row heights are cached because log
// entries can wrap to up to six lines.
func (u *UI) settingsLogList(snap appcore.Snapshot) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(400))
		}
		gtx.Constraints.Min.X = W
		logs := snap.Logs
		n := len(logs)
		if n == 0 {
			return layout.Dimensions{Size: image.Pt(W, 0)}
		}
		spacing := gtx.Dp(unit.Dp(4))
		timeW := gtx.Dp(unit.Dp(66))
		gap := gtx.Dp(unit.Dp(8))
		mw := maxInt(40, W-timeW-gap)
		key := logLayoutKey{
			count: n, width: W, metric: gtx.Metric,
			firstTime: logs[0].Time.UnixNano(), firstMsg: logs[0].Message,
			lastTime: logs[n-1].Time.UnixNano(), lastMsg: logs[n-1].Message,
		}
		if !u.logLayoutValid || u.logLayoutKey != key {
			heights := make([]int, n)
			offsets := make([]int, n+1)
			for i := 0; i < n; i++ {
				entry := logs[n-1-i]
				td := u.measureMonoHeight(gtx, entry.Time.Format("15:04:05"), timeW, 1)
				md := u.measureMonoHeight(gtx, entry.Message, mw, 6)
				h := maxInt(td, md)
				if h <= 0 {
					h = gtx.Dp(unit.Dp(16))
				}
				heights[i] = h
				offsets[i+1] = offsets[i] + h + spacing
			}
			u.logLayout = lyricLayout{heights: heights, offsets: offsets}
			u.logLayoutKey = key
			u.logLayoutValid = true
		}
		logLayout := u.logLayout
		total := logLayout.offsets[n] - spacing
		start, end := 0, n
		if u.renderViewportActive {
			relTop := u.renderViewportOff - u.layoutOriginY
			relBottom := relTop + u.renderViewportH
			first := sort.Search(n, func(i int) bool {
				return logLayout.offsets[i]+logLayout.heights[i] >= relTop
			})
			last := sort.Search(n, func(i int) bool {
				return logLayout.offsets[i] >= relBottom
			})
			if last < first {
				last = first
			}
			start = maxInt(0, first-virtualListBufferRows)
			end = minInt(n, last+virtualListBufferRows)
		}
		for i := start; i < end; i++ {
			entry := logs[n-1-i]
			y := logLayout.offsets[i]
			h := logLayout.heights[i]
			withRect(gtx, image.Rect(0, y, W, y+h), func(rg layout.Context) layout.Dimensions {
				return u.settingsLogLine(entry)(rg)
			})
		}
		return layout.Dimensions{Size: image.Pt(W, total)}
	}
}

func (u *UI) settingsDeveloperPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	cfg := snap.Cfg
	host := strings.TrimSpace(cfg.ExternalServiceURL)
	if host == "" {
		host = "127.0.0.1"
	}
	port := cfg.ExternalServicePort
	if port <= 0 {
		port = 5030
	}
	user := strings.TrimSpace(cfg.SlskdUsername)
	if user == "" {
		user = "slskd"
	}
	u.settingsPrefillOnce("settings:slskd:host", host)
	u.settingsPrefillOnce("settings:slskd:port", strconv.Itoa(port))
	u.settingsPrefillOnce("settings:slskd:user", user)

	betaCard := u.settingsCard("",
		u.settingsToggleRow("settings:developer:beta", i18n.T("Developer Options"), i18n.T("Get It on the radar, Soulseek and lyrics saved to the server"), cfg.BetaFeaturesEnabled, th, func(v bool) {
			u.core.SetBetaFeaturesEnabled(v)
		}),
	)

	slskdChildren := []layout.Widget{
		u.settingsField("settings:slskd:host", i18n.T("Host"), "127.0.0.1", false, th, nil, nil),
		u.settingsField("settings:slskd:port", i18n.T("Port"), "5030", false, th, nil, nil),
		u.settingsField("settings:slskd:user", i18n.T("Username"), "slskd", false, th, nil, nil),
		u.settingsField("settings:slskd:pass", i18n.T("Password"), i18n.T("Password"), true, th, nil, nil),
		u.settingsActions(th, settingsAction{
			Key:  "settings:developer:slskd:save",
			Spec: buttonSpec{Label: i18n.T("Save"), Accent: true},
			OnClick: func() {
				h := strings.TrimSpace(u.editorText("settings:slskd:host"))
				if h == "" {
					h = host
				}
				p := port
				if parsed, err := strconv.Atoi(strings.TrimSpace(u.editorText("settings:slskd:port"))); err == nil && parsed > 0 && parsed <= 65535 {
					p = parsed
				}
				usr := strings.TrimSpace(u.editorText("settings:slskd:user"))
				if usr == "" {
					usr = user
				}
				pass := u.editorText("settings:slskd:pass")
				u.core.SetSlskdSettings(h, p, usr, pass)
			},
		}),
		u.settingsNote(i18n.T("slskd's own web sign-in, not your Soulseek account."), colMuted),
	}
	slskdCard := u.settingsCard(i18n.T("slskd Connection"), slskdChildren...)

	items := []layout.Widget{
		u.settingsPaneHeading(i18n.T("Developer")),
		betaCard,
		slskdCard,
	}

	if cfg.BetaFeaturesEnabled {
		logChildren := []layout.Widget{}
		if len(snap.Logs) == 0 {
			logChildren = append(logChildren, u.settingsNote(i18n.T("No logs yet"), colTextDim))
		} else {
			logChildren = append(logChildren, u.settingsLogList(snap))
		}
		copyAll := func() {
			lines := make([]string, 0, len(snap.Logs))
			for i := len(snap.Logs) - 1; i >= 0; i-- {
				entry := snap.Logs[i]
				lines = append(lines, entry.Time.Format("15:04:05")+" "+entry.Message)
			}
			u.settingsClipboardText = strings.Join(lines, "\n")
			u.settingsLogsCopied = true
		}
		logChildren = append(logChildren,
			u.settingsActions(th,
				settingsAction{Key: "settings:developer:logs:copy", Spec: buttonSpec{Label: i18n.T("Copy All"), Disabled: len(snap.Logs) == 0}, OnClick: copyAll},
				settingsAction{Key: "settings:developer:logs:clear", Spec: buttonSpec{Label: i18n.T("Clear Logs"), Flat: true, Disabled: len(snap.Logs) == 0}, OnClick: func() {
					u.settingsLogsCopied = false
					u.core.ClearLogs()
				}},
			),
		)
		if u.settingsLogsCopied {
			logChildren = append(logChildren, u.settingsNote(i18n.T("Logs copied"), settingsOKColor))
		}
		items = append(items, u.settingsCard(i18n.T("View Logs"), logChildren...))
	}

	return u.settingsStack(items...)
}

// --- 13. About ---

func (u *UI) settingsAboutPane(snap appcore.Snapshot, th uiTheme) layout.Widget {
	hero := u.settingsCard("",
		func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			if W <= 0 {
				W = gtx.Constraints.Min.X
			}
			if W <= 0 {
				W = gtx.Dp(unit.Dp(400))
			}
			gtx.Constraints.Min.X = W
			d := u.drawTextFlow(gtx, 0, 0, W, i18n.T("Your music. Your server."), textOptions{size: 32, color: colText, heading: true})
			return layout.Dimensions{Size: image.Pt(W, d.Size.Y)}
		},
		u.settingsNote(i18n.Tf("Version %s", appcore.AppVersion), colTextDim),
		u.settingsActions(th, settingsAction{
			Key:  "settings:about:copy-version",
			Spec: buttonSpec{Label: i18n.T("Copy"), Flat: true},
			OnClick: func() {
				u.settingsClipboardText = appDisplayName + " " + appcore.AppVersion
				u.settingsVersionCopied = true
			},
		}),
		func() layout.Widget {
			if u.settingsVersionCopied {
				return u.settingsNote(i18n.T("Version copied"), settingsOKColor)
			}
			return u.spacer(0)
		}(),
	)

	stats := u.settingsCard(i18n.T("Server Statistics"),
		u.settingsValueRow(i18n.T("Songs"), strconv.Itoa(len(snap.LibrarySongs))),
		u.settingsValueRow(i18n.T("Albums"), strconv.Itoa(len(snap.LibraryAlbums))),
		u.settingsValueRow(i18n.T("Artists"), strconv.Itoa(len(snap.LibraryArtists))),
		u.settingsValueRow(i18n.T("Playlists"), strconv.Itoa(len(snap.Playlists))),
	)

	links := u.settingsCard(i18n.T("Links"),
		u.settingsLinkRow("settings:about:link:source", i18n.T("Source & updates"), "https://github.com/noanGit/aura-crossplatform", th),
		u.settingsLinkRow("settings:about:link:privacy", i18n.T("Privacy Policy"), "https://github.com/noanGit/aura-crossplatform/blob/main/PRIVACY.md", th),
	)

	logoutLabel := i18n.T("Log Out")
	if u.settingsLogoutConfirm {
		logoutLabel = i18n.T("Confirm Log Out?")
	}
	logoutCard := u.settingsCard(i18n.T("Log Out"),
		u.settingsNote(i18n.T("Sign out of this server."), colTextDim),
		u.settingsActions(th, settingsAction{
			Key: "settings:about:logout",
			Spec: buttonSpec{
				Label:      logoutLabel,
				HasBgColor: true,
				BgColor:    settingsDestruct,
				TextSize:   13,
			},
			OnClick: func() {
				if u.settingsLogoutConfirm {
					u.settingsLogoutConfirm = false
					u.core.Logout()
				} else {
					u.settingsLogoutConfirm = true
				}
			},
		}),
	)

	return u.settingsStack(
		u.settingsPaneHeading(i18n.T("About")),
		hero,
		stats,
		links,
		logoutCard,
	)
}
