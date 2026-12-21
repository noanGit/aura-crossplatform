package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"strings"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/downloads"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/f32"
	"gioui.org/io/key"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/text"
	"gioui.org/unit"
	"gioui.org/widget"
)

func (u *UI) drawSidebarSearch(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	u.focusWrap(gtx, "search", func(g layout.Context) layout.Dimensions {
		u.drawSidebarSearchContent(g, snap, th, W, H)
		return layout.Dimensions{Size: image.Pt(W, H)}
	}, func() {
		u.editorState("search").focusRequest = true
	})
}

func (u *UI) drawSidebarSearchContent(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	st := u.editorState("search")
	if !st.initialized {
		st.initialized = true
		st.ed.SingleLine = true
		st.ed.Submit = true
		st.ed.WrapPolicy = text.WrapWords
	}
	if st.focusRequest {
		gtx.Execute(key.FocusCmd{Tag: &st.ed})
		st.focusRequest = false
	}
	for {
		ev, ok := st.ed.Update(gtx)
		if !ok {
			break
		}
		u.invalidateOnce = true
		switch ev.(type) {
		case widget.ChangeEvent:
			u.searchQuery = st.ed.Text()
			u.suggestHidden = false
			u.suggestions = nil
		case widget.SubmitEvent:
			text := st.ed.Text()
			u.searchQuery = text
			u.suggestHidden = true
			u.suggestions = nil
			u.core.StartSearch(text)
			st.focusRequest = true
		}
	}
	if st.focusRequest {
		gtx.Execute(key.FocusCmd{Tag: &st.ed})
		st.focusRequest = false
	}
	focused := gtx.Focused(&st.ed)
	r := image.Rect(0, 0, W, H)
	radius := H / 2
	bgAlpha := uint8(0x14)
	if focused {
		bgAlpha = 0x24
	}
	fillRRect(gtx, r, radius, surfaceA(bgAlpha))
	if focused {
		strokeRRect(gtx, image.Rect(0, 0, W-1, H-1), radius, float32(maxInt(1, gtx.Dp(unit.Dp(1.5)))), withAlpha(th.accent, 0xD8))
	} else {
		strokeRRect(gtx, image.Rect(0, 0, W-1, H-1), radius, 1, surfaceA(0x12))
	}
	iconSize := 15
	iconTint := colTextDim
	if focused {
		iconTint = th.accent
	}
	u.drawIconTintAt(gtx, gtx.Dp(unit.Dp(13)), (H-iconSize)/2, "search", iconSize, iconTint)
	textX := gtx.Dp(unit.Dp(36))
	textW := W - textX - gtx.Dp(unit.Dp(42))
	fontSize := unit.Sp(15)
	lineH := gtx.Sp(fontSize) + gtx.Dp(unit.Dp(6))
	if lineH > H-6 {
		lineH = H - 6
	}
	textY := (H - lineH) / 2
	if st.ed.Len() == 0 {
		u.drawTextRow(gtx, image.Rect(textX, 0, W-42, H), i18n.T("Search"), textOptions{size: fontSize, color: colTextDim})
		u.drawTextRow(gtx, image.Rect(W-58, 0, W-12, H), "Ctrl F", textOptions{size: 11, color: colMuted, align: text.End})
	}
	tm := op.Record(gtx.Ops)
	paint.ColorOp{Color: colText}.Add(gtx.Ops)
	textMat := tm.Stop()
	sm := op.Record(gtx.Ops)
	paint.ColorOp{Color: withAlpha(th.accent, 0x66)}.Add(gtx.Ops)
	selMat := sm.Stop()
	innerClip := clip.Rect(image.Rect(textX, 0, W-8, H)).Push(gtx.Ops)
	tr := op.Offset(image.Pt(textX, textY)).Push(gtx.Ops)
	eg := gtx
	eg.Constraints = layout.Constraints{Min: image.Pt(maxInt(10, textW), lineH), Max: image.Pt(maxInt(10, textW), lineH)}
	st.ed.Layout(eg, u.shaper, textFont(false), fontSize, textMat, selMat)
	tr.Pop()
	innerClip.Pop()

	// recompute suggestions when query or library changed
	if !u.suggestHidden {
		q := strings.TrimSpace(st.ed.Text())
		libSig := fmt.Sprintf("%d/%d/%d", len(snap.LibraryArtists), len(snap.LibraryAlbums), len(snap.LibrarySongs))
		if q == "" {
			u.suggestions = nil
			u.lastSuggestQuery = ""
			u.lastSuggestLib = libSig
		} else if q != u.lastSuggestQuery || libSig != u.lastSuggestLib {
			u.suggestions = u.core.Suggestions(q)
			u.lastSuggestQuery = q
			u.lastSuggestLib = libSig
		}
	} else {
		u.suggestions = nil
	}
}

func (u *UI) drawSuggestionsOverlay(gtx layout.Context, snap appcore.Snapshot, W, H int) {
	if len(u.suggestions) == 0 {
		return
	}
	x := u.searchRect.Min.X
	y := u.searchRect.Max.Y + 4
	sw := u.searchRect.Dx()
	rowH := 34
	ph := len(u.suggestions)*rowH + 10
	rect := image.Rect(x, y, x+sw, y+ph)
	u.suggestionsRect = rect
	glassPanel(gtx, rect, 12)
	withRect(gtx, rect, func(g layout.Context) layout.Dimensions {
		curW, curH := rect.Dx(), rect.Dy()
		for i, s := range u.suggestions {
			idx := i
			sg := s
			ry := 5 + i*rowH
			withRect(g, image.Rect(5, ry, curW-5, ry+rowH), func(rg layout.Context) layout.Dimensions {
				_, c := u.clickable(rg, fmt.Sprintf("suggest:%d", idx), func(dg layout.Context) layout.Dimensions {
					kindW := gtxDp(dg, 52)
					u.drawTextRow(dg, image.Rect(8, 0, curW-14-kindW, rowH), sg.Text, textOptions{size: 13, color: colText})
					u.drawTextRow(dg, image.Rect(curW-14-kindW, 0, curW-14, rowH), i18n.T(sg.Kind), textOptions{size: 11, color: colMuted, align: text.End})
					return layout.Dimensions{Size: image.Pt(curW-10, rowH)}
				}, func(dg layout.Context, sz image.Point, c *clickArea) {
					fillHoverRRect(dg, image.Rectangle{Max: sz}, 7, hoverA(0x0C), c.hoverT())
				})
				if c.clicked {
					u.core.OpenSuggestion(sg)
					u.suggestHidden = true
					u.suggestions = nil
				}
				return layout.Dimensions{Size: image.Pt(curW-10, rowH)}
			})
		}
		return layout.Dimensions{Size: image.Pt(curW, curH)}
	})
}

func (u *UI) drawModalBackdrop(gtx layout.Context, key string, W, H int, onDismiss func()) {
	withRect(gtx, image.Rect(0, 0, W, H), func(g layout.Context) layout.Dimensions {
		_, c := u.clickable(g, key, func(dg layout.Context) layout.Dimensions {
			return layout.Dimensions{Size: image.Pt(W, H)}
		}, nil)
		if c.clicked && onDismiss != nil {
			onDismiss()
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	})
}

func (u *UI) drawServerMenuOverlay(gtx layout.Context, snap appcore.Snapshot, W, H int) {
	u.drawModalBackdrop(gtx, "servermenu:backdrop", W, H, func() { u.serverMenuOpen = false })
	th := makeTheme(snap)
	servers := snap.Cfg.Servers
	rowH := 40
	sep := 9
	ph := 12 + len(servers)*rowH + 80 + sep + 40
	if len(servers) > 0 {
		ph += sep
	}
	pw := 264
	x := u.serverPillRect.Min.X
	if x+pw > W-8 {
		x = W - pw - 8
	}
	if x < 8 {
		x = 8
	}
	y := u.serverPillRect.Min.Y - ph - 8
	if y < 8 {
		y = u.serverPillRect.Max.Y + 8
	}
	if y+ph > H-8 {
		y = H - ph - 8
	}
	rect := image.Rect(x, y, x+pw, y+ph)
	glassPanel(gtx, rect, 14)
	withRect(gtx, rect, func(g layout.Context) layout.Dimensions {
		px, py := 6, 6
		for i, srv := range servers {
			server := srv
			idx := i
			ry := py + i*rowH
			withRect(g, image.Rect(px, ry, pw-px, ry+rowH), func(rg layout.Context) layout.Dimensions {
				_, c := u.clickable(rg, fmt.Sprintf("servermenu:item:%d:%s", idx, server.ID), func(dg layout.Context) layout.Dimensions {
					u.drawTextRow(dg, image.Rect(10, 0, pw-110, rowH), appcore.ServerDisplayName(server), textOptions{size: 13, color: colText})
					if server.ID == snap.Cfg.CurrentServer {
						u.drawTextRow(dg, image.Rect(pw-104, 0, pw-20, rowH), i18n.T("Active"), textOptions{size: 11, color: th.accent, bold: true, align: text.End})
					} else {
						u.drawTextRow(dg, image.Rect(pw-150, 0, pw-16, rowH), server.URL, textOptions{size: 11, color: colMuted, align: text.End})
					}
					return layout.Dimensions{Size: image.Pt(pw-2*px, rowH)}
				}, func(dg layout.Context, sz image.Point, c *clickArea) {
					fillHoverRRect(dg, image.Rectangle{Max: sz}, 8, hoverA(0x0C), c.hoverT())
				})
				if c.clicked {
					u.serverMenuOpen = false
					u.core.UseServer(server.ID)
				}
				return layout.Dimensions{Size: image.Pt(pw-2*px, rowH)}
			})
		}
		manageY := py + len(servers)*rowH
		if len(servers) > 0 {
			fillRect(g, image.Rect(px+8, manageY+sep/2-1, pw-px-8, manageY+sep/2+1), whiteA(0x18))
			manageY += sep
		}
		withRect(g, image.Rect(px, manageY, pw-px, manageY+40), func(rg layout.Context) layout.Dimensions {
			_, c := u.clickable(rg, "servermenu:refresh", func(dg layout.Context) layout.Dimensions {
				u.drawIconTintAt(dg, 10, (40-15)/2, "repeat", 15, colTextDim)
				u.drawTextRow(dg, image.Rect(34, 0, pw-2*px-16, 40), i18n.T("Refresh Server"), textOptions{size: 13, color: colText})
				return layout.Dimensions{Size: image.Pt(pw-2*px, 40)}
			}, func(dg layout.Context, sz image.Point, c *clickArea) {
				fillHoverRRect(dg, image.Rectangle{Max: sz}, 8, hoverA(0x0C), c.hoverT())
			})
			if c.clicked {
				u.serverMenuOpen = false
				u.core.RefreshServer()
			}
			return layout.Dimensions{Size: image.Pt(pw-2*px, 40)}
		})
		manageY += 40
		withRect(g, image.Rect(px, manageY, pw-px, manageY+40), func(rg layout.Context) layout.Dimensions {
			_, c := u.clickable(rg, "servermenu:manage", func(dg layout.Context) layout.Dimensions {
				u.drawTextRow(dg, image.Rect(10, 0, pw-2*px-16, 40), i18n.T("Manage servers..."), textOptions{size: 13, color: colText})
				return layout.Dimensions{Size: image.Pt(pw-2*px, 40)}
			}, func(dg layout.Context, sz image.Point, c *clickArea) {
				fillHoverRRect(dg, image.Rectangle{Max: sz}, 8, hoverA(0x0C), c.hoverT())
			})
			if c.clicked {
				u.serverMenuOpen = false
				u.settingsSwitchPane("servers")
				u.core.OpenSettings()
			}
			return layout.Dimensions{Size: image.Pt(pw-2*px, 40)}
		})
		manageY += 40
		fillRect(g, image.Rect(px+8, manageY+sep/2-1, pw-px-8, manageY+sep/2+1), whiteA(0x18))
		manageY += sep
		withRect(g, image.Rect(px, manageY, pw-px, manageY+40), func(rg layout.Context) layout.Dimensions {
			rowW := pw - 2*px
			incognito := !snap.Cfg.DiscordEnabled
			_, c := u.clickable(rg, "servermenu:incognito", func(dg layout.Context) layout.Dimensions {
				labelColor := colText
				if incognito {
					labelColor = th.accent
				}
				u.drawTextRow(dg, image.Rect(10, 0, rowW-62, 40), i18n.T("Incognito Mode"), textOptions{size: 13, color: labelColor})
				withRect(dg, image.Rect(rowW-54, 8, rowW-12, 32), func(sg layout.Context) layout.Dimensions {
					drawSwitchView(sg, 42, 24, incognito, th)
					return layout.Dimensions{Size: image.Pt(42, 24)}
				})
				return layout.Dimensions{Size: image.Pt(rowW, 40)}
			}, func(dg layout.Context, sz image.Point, c *clickArea) {
				fillHoverRRect(dg, image.Rectangle{Max: sz}, 8, hoverA(0x0C), c.hoverT())
			})
			if c.clicked {
				u.core.SetDiscordEnabled(!snap.Cfg.DiscordEnabled)
			}
			return layout.Dimensions{Size: image.Pt(rowW, 40)}
		})
		return layout.Dimensions{Size: rect.Size()}
	})
}

type menuItemKind uint8

const (
	menuItemAction menuItemKind = iota
	menuItemDivider
	menuItemRating
	menuItemStatus
)

type menuItem struct {
	kind     menuItemKind
	icon     string
	label    string
	action   func()
	onRate   func(int)
	accent   bool
	disabled bool
	value    int
}

// vector menu icons: the embedded icon set covers the media controls, while
// these small symbols follow the SF Symbols feel of the official Aura menu.
func fillMenuEllipse(g layout.Context, r image.Rectangle, c color.NRGBA) {
	if r.Dx() <= 0 || r.Dy() <= 0 {
		return
	}
	defer clip.Ellipse(r).Op(g.Ops).Push(g.Ops).Pop()
	paint.Fill(g.Ops, c)
}

func strokeMenuEllipse(g layout.Context, r image.Rectangle, width float32, c color.NRGBA) {
	if r.Dx() <= 0 || r.Dy() <= 0 {
		return
	}
	defer clip.Stroke{Path: clip.Ellipse(r).Path(g.Ops), Width: width}.Op().Push(g.Ops).Pop()
	paint.Fill(g.Ops, c)
}

func strokeMenuPath(g layout.Context, width float32, c color.NRGBA, build func(p *clip.Path)) {
	var p clip.Path
	p.Begin(g.Ops)
	build(&p)
	defer clip.Stroke{Path: p.End(), Width: width}.Op().Push(g.Ops).Pop()
	paint.Fill(g.Ops, c)
}

func drawTrackMenuVectorIcon(g layout.Context, r image.Rectangle, name string, tint color.NRGBA, th uiTheme) {
	w := float32(maxInt(1, g.Dp(unit.Dp(1.5))))
	x, y := float32(r.Min.X), float32(r.Min.Y)
	bw, bh := float32(r.Dx()), float32(r.Dy())
	pt := func(nx, ny float32) f32.Point { return f32.Pt(x+nx*bw, y+ny*bh) }
	switch name {
	case "info":
		strokeMenuEllipse(g, image.Rect(int(x+bw*0.10), int(y+bh*0.10), int(x+bw*0.90), int(y+bh*0.90)), w, tint)
		fillRRect(g, image.Rect(int(x+bw*0.46), int(y+bh*0.42), int(x+bw*0.54), int(y+bh*0.72)), maxInt(1, int(bw*0.04)), tint)
		fillMenuEllipse(g, image.Rect(int(x+bw*0.43), int(y+bh*0.22), int(x+bw*0.57), int(y+bh*0.36)), tint)
	case "share":
		strokeMenuPath(g, w, tint, func(p *clip.Path) {
			p.MoveTo(pt(0.28, 0.58))
			p.LineTo(pt(0.28, 0.86))
			p.LineTo(pt(0.72, 0.86))
			p.LineTo(pt(0.72, 0.58))
		})
		strokeMenuPath(g, w, tint, func(p *clip.Path) {
			p.MoveTo(pt(0.50, 0.68))
			p.LineTo(pt(0.50, 0.14))
			p.MoveTo(pt(0.28, 0.32))
			p.LineTo(pt(0.50, 0.12))
			p.LineTo(pt(0.72, 0.32))
		})
	case "folder":
		strokeMenuPath(g, w, tint, func(p *clip.Path) {
			p.MoveTo(pt(0.12, 0.80))
			p.LineTo(pt(0.12, 0.22))
			p.LineTo(pt(0.38, 0.22))
			p.LineTo(pt(0.48, 0.36))
			p.LineTo(pt(0.88, 0.36))
			p.LineTo(pt(0.88, 0.80))
			p.Close()
		})
	case "trash":
		strokeMenuPath(g, w, tint, func(p *clip.Path) {
			p.MoveTo(pt(0.16, 0.28))
			p.LineTo(pt(0.84, 0.28))
			p.MoveTo(pt(0.38, 0.28))
			p.LineTo(pt(0.42, 0.14))
			p.LineTo(pt(0.58, 0.14))
			p.LineTo(pt(0.62, 0.28))
			p.MoveTo(pt(0.26, 0.28))
			p.LineTo(pt(0.32, 0.86))
			p.LineTo(pt(0.68, 0.86))
			p.LineTo(pt(0.74, 0.28))
			p.MoveTo(pt(0.43, 0.43))
			p.LineTo(pt(0.43, 0.72))
			p.MoveTo(pt(0.57, 0.43))
			p.LineTo(pt(0.57, 0.72))
		})
	case "link":
		strokeRRect(g, image.Rect(int(x+bw*0.08), int(y+bh*0.32), int(x+bw*0.58), int(y+bh*0.68)), maxInt(2, int(bh*0.18)), w, tint)
		strokeRRect(g, image.Rect(int(x+bw*0.42), int(y+bh*0.32), int(x+bw*0.92), int(y+bh*0.68)), maxInt(2, int(bh*0.18)), w, tint)
	case "check-circle":
		fillMenuEllipse(g, r, tint)
		strokeMenuPath(g, float32(maxInt(1, g.Dp(unit.Dp(1.8)))), th.accentFg, func(p *clip.Path) {
			p.MoveTo(pt(0.30, 0.52))
			p.LineTo(pt(0.44, 0.66))
			p.LineTo(pt(0.72, 0.36))
		})
	}
}

func (u *UI) drawTrackMenuIcon(g layout.Context, r image.Rectangle, item menuItem, tint color.NRGBA, th uiTheme) {
	switch item.icon {
	case "":
		return
	case "favorite":
		if item.accent {
			drawHeartFilled(g, r, tint)
		} else {
			u.drawIconTintCentered(g, r, "heart", 16, tint)
		}
	case "info", "share", "folder", "trash", "link", "check-circle":
		drawTrackMenuVectorIcon(g, r, item.icon, tint, th)
	default:
		u.drawIconTintCentered(g, r, item.icon, 16, tint)
	}
}

func menuCenteredRect(box image.Rectangle, w, h int) image.Rectangle {
	x := box.Min.X + (box.Dx()-w)/2
	y := box.Min.Y + (box.Dy()-h)/2
	return image.Rect(x, y, x+w, y+h)
}

func (u *UI) drawMenuRow(g layout.Context, menuKey string, idx int, item menuItem, innerW, rowY, rowH, labelX int, th uiTheme) {
	key := fmt.Sprintf("%s:item:%d", menuKey, idx)
	rowRect := image.Rect(0, rowY, innerW, rowY+rowH)
	iconSize := g.Dp(unit.Dp(16))
	iconPad := g.Dp(unit.Dp(8))
	iconBox := image.Rect(iconPad, 0, iconPad+iconSize+iconPad, rowH)
	drawContent := func(dg layout.Context) layout.Dimensions {
		hover := float32(0)
		if !item.disabled && item.kind != menuItemStatus {
			hover = u.clickState(key).hoverT()
		}
		labelCol := colText
		iconTint := colTextDim
		if item.disabled {
			labelCol = colMuted
			iconTint = colMuted
		} else if item.kind == menuItemStatus {
			labelCol = colTextDim
			iconTint = th.accent
		} else if item.accent {
			iconTint = th.accent
		}
		if hover > 0.35 {
			labelCol = th.accentFg
			iconTint = th.accentFg
		}
		u.drawTrackMenuIcon(dg, menuCenteredRect(iconBox, iconSize, iconSize), item, iconTint, th)
		if item.label != "" {
			u.drawTextRow(dg, image.Rect(labelX, 0, innerW-10, rowH), item.label, textOptions{size: 13, color: labelCol})
		}
		return layout.Dimensions{Size: image.Pt(innerW, rowH)}
	}
	if item.disabled || item.kind == menuItemStatus {
		withRect(g, rowRect, func(rg layout.Context) layout.Dimensions {
			drawContent(rg)
			return layout.Dimensions{Size: image.Pt(innerW, rowH)}
		})
		return
	}
	withRect(g, rowRect, func(rg layout.Context) layout.Dimensions {
		_, c := u.clickable(rg, key, drawContent, func(dg layout.Context, sz image.Point, c *clickArea) {
			fillHoverRRect(dg, image.Rectangle{Max: sz}, dg.Dp(unit.Dp(8)), th.accent, c.hoverT())
		})
		if c.clicked && item.action != nil {
			item.action()
		}
		return layout.Dimensions{Size: image.Pt(innerW, rowH)}
	})
}

func (u *UI) drawMenuRatingRow(g layout.Context, menuKey string, item menuItem, innerW, rowY, rowH, labelX int, th uiTheme) {
	withRect(g, image.Rect(0, rowY, innerW, rowY+rowH), func(rg layout.Context) layout.Dimensions {
		u.drawTextRow(rg, image.Rect(labelX, 0, innerW-10, rowH), i18n.T("Rating"), textOptions{size: 13, color: colText})
		starBox := rg.Dp(unit.Dp(22))
		starR := rg.Dp(unit.Dp(7))
		if starR < 4 {
			starR = 4
		}
		start := innerW - rg.Dp(unit.Dp(8)) - starBox*5
		if minStart := labelX + rg.Dp(unit.Dp(48)); start < minStart {
			start = minStart
		}
		for s := 1; s <= 5; s++ {
			star := s
			key := fmt.Sprintf("%s:rate:%d", menuKey, star)
			sr := image.Rect(start+(star-1)*starBox, 0, start+star*starBox, rowH)
			withRect(rg, sr, func(sg layout.Context) layout.Dimensions {
				_, c := u.clickable(sg, key, func(dg layout.Context) layout.Dimensions {
					col := surfaceA(0x55)
					if star <= item.value {
						col = th.accent
					} else if u.clickState(key).hoverT() > 0.001 {
						col = surfaceA(0x88)
					}
					drawStar(dg, image.Pt(sr.Dx()/2, rowH/2), starR, col)
					return layout.Dimensions{Size: sr.Size()}
				}, func(dg layout.Context, sz image.Point, c *clickArea) {
					d := minInt(sz.X, sz.Y) - dg.Dp(unit.Dp(6))
					if d < 8 {
						d = minInt(sz.X, sz.Y)
					}
					x, y := (sz.X-d)/2, (sz.Y-d)/2
					fillHoverRRect(dg, image.Rect(x, y, x+d, y+d), d/2, hoverA(0x18), c.hoverT())
				})
				if c.clicked && item.onRate != nil {
					next := star
					if next == item.value {
						next = 0
					}
					item.onRate(next)
				}
				return layout.Dimensions{Size: sr.Size()}
			})
		}
		return layout.Dimensions{Size: image.Pt(innerW, rowH)}
	})
}

// drawMenuPopup lays out a shared glass context menu at pos. menuKey namespaces
// pointer state and scroll state so each kind of context menu is independent.
func (u *UI) drawMenuPopup(gtx layout.Context, snap appcore.Snapshot, W, H int, menuKey string, pos image.Point, items []menuItem, onDismiss func()) {
	u.drawModalBackdrop(gtx, menuKey+":backdrop", W, H, onDismiss)
	for len(items) > 0 && items[len(items)-1].kind == menuItemDivider {
		items = items[:len(items)-1]
	}
	if len(items) == 0 {
		return
	}
	th := makeTheme(snap)
	pw := gtx.Dp(unit.Dp(276))
	if pw > W-16 {
		pw = W - 16
	}
	if pw < 180 {
		pw = 180
	}
	rowH := gtx.Dp(unit.Dp(34))
	dividerH := gtx.Dp(unit.Dp(9))
	pad := gtx.Dp(unit.Dp(6))
	labelX := gtx.Dp(unit.Dp(38))
	contentH := pad * 2
	for _, it := range items {
		if it.kind == menuItemDivider {
			contentH += dividerH
		} else {
			contentH += rowH
		}
	}
	maxH := H - 24
	if maxH > 620 {
		maxH = 620
	}
	ph := contentH
	if ph > maxH {
		ph = maxH
	}
	x := pos.X
	y := pos.Y
	if x+pw > W-8 {
		x = W - pw - 8
	}
	if x < 8 {
		x = 8
	}
	if y+ph > H-8 {
		y = H - ph - 8
	}
	if y < 8 {
		y = 8
	}
	rect := image.Rect(x, y, x+pw, y+ph)
	glassPanel(gtx, rect, 14)
	withRect(gtx, rect, func(g layout.Context) layout.Dimensions {
		u.scrollArea(g, menuKey+":scroll", func(g layout.Context) layout.Dimensions {
			return layout.Inset{Top: unit.Dp(6), Left: unit.Dp(6), Right: unit.Dp(6), Bottom: unit.Dp(6)}.Layout(g, func(g layout.Context) layout.Dimensions {
				return u.fullWidth(g, func(g layout.Context) layout.Dimensions {
					innerW := g.Constraints.Max.X
					y := 0
					for i, it := range items {
						switch it.kind {
						case menuItemDivider:
							lineY := y + dividerH/2
							inset := g.Dp(unit.Dp(8))
							fillRect(g, image.Rect(inset, lineY, innerW-inset, lineY+1), surfaceA(0x18))
							y += dividerH
						case menuItemRating:
							u.drawMenuRatingRow(g, menuKey, it, innerW, y, rowH, labelX, th)
							y += rowH
						default:
							u.drawMenuRow(g, menuKey, i, it, innerW, y, rowH, labelX, th)
							y += rowH
						}
					}
					return layout.Dimensions{Size: image.Pt(innerW, y)}
				})
			})
		})
		return layout.Dimensions{Size: rect.Size()}
	})
}

func (u *UI) drawTrackMenuOverlay(gtx layout.Context, snap appcore.Snapshot, W, H int) {
	song := u.trackMenuSong
	starred := songStarred(song, snap)
	rating := song.UserRating
	if v, ok := snap.Ratings[song.ID]; ok {
		rating = v
	}
	if rating < 0 {
		rating = 0
	} else if rating > 5 {
		rating = 5
	}
	closeAnd := func(fn func()) func() {
		return func() {
			u.trackMenuOpen = false
			if fn != nil {
				fn()
			}
		}
	}
	var items []menuItem
	addDivider := func() {
		if len(items) > 0 && items[len(items)-1].kind != menuItemDivider {
			items = append(items, menuItem{kind: menuItemDivider})
		}
	}
	items = append(items,
		menuItem{icon: "play", label: i18n.T("Play"), action: closeAnd(func() { u.core.PlayNow(song) })},
		menuItem{icon: "next", label: i18n.T("Play Next"), action: closeAnd(func() { u.core.QueueNext(song) })},
		menuItem{icon: "queue", label: i18n.T("Add to Queue"), action: closeAnd(func() { u.core.QueueAdd(song) })},
	)
	addDivider()
	items = append(items,
		menuItem{icon: "favorite", label: favoriteLabel(starred), accent: starred, action: closeAnd(func() { u.core.ToggleFavorite(song) })},
		menuItem{kind: menuItemRating, label: i18n.T("Rating"), value: rating, onRate: func(next int) {
			u.trackMenuOpen = false
			if u.core != nil {
				u.core.SetSongRating(song, next)
			}
		}},
		menuItem{icon: "playlist", label: i18n.T("Add to Playlist"), action: closeAnd(func() { u.openAddToPlaylistModal(song, snap) })},
	)
	addDivider()
	items = append(items, menuItem{icon: "radar", label: i18n.T("Start Radio"), action: closeAnd(func() { u.core.StartTrackRadio(song) })})
	if song.AlbumID != "" {
		items = append(items, menuItem{icon: "disc", label: i18n.T("Go to Album"), action: closeAnd(func() { u.core.GoToAlbum(song) })})
	}
	if song.ArtistID != "" {
		items = append(items, menuItem{icon: "person", label: i18n.T("Go to Artist"), action: closeAnd(func() { u.core.GoToArtist(song) })})
	}
	if song.Path != "" {
		items = append(items, menuItem{icon: "folder", label: i18n.T("Show in Folder"), action: closeAnd(func() { u.core.ShowTrackPath(song) })})
	}
	addDivider()
	items = append(items,
		menuItem{icon: "link", label: i18n.T("Copy Song Link"), action: closeAnd(func() { u.core.CopySongLink(song) })},
		menuItem{icon: "share", label: i18n.T("Share"), action: closeAnd(func() { u.openShareModal(song) })},
		menuItem{icon: "info", label: i18n.T("Song Info…"), action: closeAnd(func() { u.openTrackInfoModal(song) })},
	)
	addDivider()
	if job, ok := downloadJobForSong(snap, song.ID); ok {
		items = append(items,
			menuItem{kind: menuItemStatus, icon: "check-circle", label: i18n.T("Downloaded")},
			menuItem{icon: "trash", label: i18n.T("Remove Download"), action: closeAnd(func() { u.core.DownloadRemove(job.ID, true) })},
		)
	} else {
		items = append(items, menuItem{icon: "download", label: i18n.T("Download"), action: closeAnd(func() { u.core.DownloadSong(song) })})
	}
	u.drawMenuPopup(gtx, snap, W, H, "trackmenu", u.trackMenuPos, items, func() { u.trackMenuOpen = false })
}

func (u *UI) openAlbumMenu(album subsonic.Album) {
	if album.ID == "" {
		return
	}
	u.albumMenuOpen = true
	u.albumMenuAlbum = album
	u.albumMenuPos = image.Pt(int(u.rootPointer.pos.X), int(u.rootPointer.pos.Y))
	u.trackMenuOpen = false
	u.artistMenuOpen = false
	u.serverMenuOpen = false
	u.tunerOpen = false
	u.suggestHidden = true
	u.suggestions = nil
}

func (u *UI) openArtistMenu(artist subsonic.Artist) {
	if artist.ID == "" {
		return
	}
	u.artistMenuOpen = true
	u.artistMenuArtist = artist
	u.artistMenuPos = image.Pt(int(u.rootPointer.pos.X), int(u.rootPointer.pos.Y))
	u.trackMenuOpen = false
	u.albumMenuOpen = false
	u.serverMenuOpen = false
	u.tunerOpen = false
	u.suggestHidden = true
	u.suggestions = nil
}

func albumStarred(album subsonic.Album, snap appcore.Snapshot) bool {
	if album.ID == "" {
		return false
	}
	if v, ok := snap.AlbumFavOverrides[album.ID]; ok {
		return v
	}
	if album.Starred != "" {
		return true
	}
	for _, item := range snap.LibraryStarred.Albums {
		if item.ID == album.ID {
			return true
		}
	}
	return false
}

func artistStarred(artist subsonic.Artist, snap appcore.Snapshot) bool {
	if artist.ID == "" {
		return false
	}
	if v, ok := snap.ArtistFavOverrides[artist.ID]; ok {
		return v
	}
	if artist.Starred != "" {
		return true
	}
	for _, item := range snap.LibraryStarred.Artists {
		if item.ID == artist.ID {
			return true
		}
	}
	return false
}

func albumDownloadsComplete(album subsonic.Album, snap appcore.Snapshot) bool {
	if album.ID == "" || album.SongCount <= 0 {
		return false
	}
	seen := map[string]bool{}
	for _, job := range snap.Downloads {
		if job.Status != downloads.StatusCompleted {
			continue
		}
		if job.Group == "album:"+album.ID && job.SongID != "" {
			seen[job.SongID] = true
		}
	}
	for _, song := range snap.LibrarySongs {
		if song.AlbumID == album.ID && song.ID != "" && snap.DownloadedSongIDs[song.ID] {
			seen[song.ID] = true
		}
	}
	return len(seen) >= album.SongCount
}

func (u *UI) drawAlbumMenuOverlay(gtx layout.Context, snap appcore.Snapshot, W, H int) {
	album := u.albumMenuAlbum
	if album.ID == "" {
		u.albumMenuOpen = false
		return
	}
	closeAnd := func(fn func()) func() {
		return func() {
			u.albumMenuOpen = false
			if fn != nil {
				fn()
			}
		}
	}
	var items []menuItem
	addDivider := func() {
		if len(items) > 0 && items[len(items)-1].kind != menuItemDivider {
			items = append(items, menuItem{kind: menuItemDivider})
		}
	}
	items = append(items,
		menuItem{icon: "play", label: i18n.T("Play"), action: closeAnd(func() { u.core.PlayAlbumByID(album.ID) })},
		menuItem{icon: "shuffle", label: i18n.T("Shuffle"), action: closeAnd(func() { u.core.PlayAlbumShuffleByID(album.ID) })},
	)
	addDivider()
	items = append(items,
		menuItem{icon: "next", label: i18n.T("Play Next"), action: closeAnd(func() { u.core.QueueAlbumByID(album.ID, true) })},
		menuItem{icon: "queue", label: i18n.T("Add to Queue"), action: closeAnd(func() { u.core.QueueAlbumByID(album.ID, false) })},
	)
	addDivider()
	items = append(items, menuItem{icon: "radar", label: i18n.T("Start Radio"), action: closeAnd(func() { u.core.StartAlbumRadio(album) })})
	addDivider()
	starred := albumStarred(album, snap)
	items = append(items, menuItem{icon: "favorite", label: favoriteLabel(starred), accent: starred, action: closeAnd(func() { u.core.ToggleFavoriteAlbum(album) })})
	if albumDownloadsComplete(album, snap) {
		items = append(items, menuItem{icon: "trash", label: i18n.T("Remove Download"), action: closeAnd(func() { u.core.RemoveAlbumDownloads(album) })})
	} else {
		items = append(items, menuItem{icon: "download", label: i18n.T("Download Album"), action: closeAnd(func() {
			u.core.DownloadAlbum(subsonic.AlbumWithSongs{Album: album})
		})})
	}
	addDivider()
	items = append(items, menuItem{icon: "share", label: i18n.T("Share"), action: closeAnd(func() { u.openShareAlbumModal(album) })})
	if album.ArtistID != "" {
		artistName := album.Artist
		if artistName == "" && len(album.Artists) > 0 {
			artistName = album.Artists[0].Name
		}
		items = append(items, menuItem{icon: "person", label: i18n.T("Go to Artist"), action: closeAnd(func() {
			u.core.OpenArtist(subsonic.Artist{ID: album.ArtistID, Name: artistName})
		})})
	}
	u.drawMenuPopup(gtx, snap, W, H, "albummenu", u.albumMenuPos, items, func() { u.albumMenuOpen = false })
}

func (u *UI) drawArtistMenuOverlay(gtx layout.Context, snap appcore.Snapshot, W, H int) {
	artist := u.artistMenuArtist
	if artist.ID == "" {
		u.artistMenuOpen = false
		return
	}
	closeAnd := func(fn func()) func() {
		return func() {
			u.artistMenuOpen = false
			if fn != nil {
				fn()
			}
		}
	}
	var items []menuItem
	addDivider := func() {
		if len(items) > 0 && items[len(items)-1].kind != menuItemDivider {
			items = append(items, menuItem{kind: menuItemDivider})
		}
	}
	items = append(items,
		menuItem{icon: "play", label: i18n.T("Play"), action: closeAnd(func() { u.core.PlayArtistSongs(artist) })},
		menuItem{icon: "shuffle", label: i18n.T("Shuffle"), action: closeAnd(func() { u.core.PlayArtistShuffled(artist) })},
	)
	addDivider()
	items = append(items,
		menuItem{icon: "next", label: i18n.T("Play Next"), action: closeAnd(func() { u.core.QueueArtistSongs(artist, true) })},
		menuItem{icon: "queue", label: i18n.T("Add to Queue"), action: closeAnd(func() { u.core.QueueArtistSongs(artist, false) })},
		menuItem{icon: "sparkle", label: i18n.T("Instant Mix"), action: closeAnd(func() { u.core.StartArtistInstantMix(artist) })},
	)
	addDivider()
	starred := artistStarred(artist, snap)
	items = append(items, menuItem{icon: "favorite", label: favoriteLabel(starred), accent: starred, action: closeAnd(func() { u.core.ToggleFavoriteArtist(artist) })})
	addDivider()
	items = append(items, menuItem{icon: "share", label: i18n.T("Share"), action: closeAnd(func() { u.openShareArtistModal(artist) })})
	u.drawMenuPopup(gtx, snap, W, H, "artistmenu", u.artistMenuPos, items, func() { u.artistMenuOpen = false })
}

func favoriteLabel(starred bool) string {
	if starred {
		return i18n.T("Unfavorite")
	}
	return i18n.T("Favorite")
}

var _ = subsonic.Song{}
