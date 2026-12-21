package gioapp

import (
	"image"
	"image/color"
	"strings"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/songlink"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/f32"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/text"
	"gioui.org/unit"
)

type sharePlatformRowSpec struct {
	platform  string
	name      string
	icon      string
	iconColor color.NRGBA
	link      *songlink.PlatformLink
}

func sharePlatformRows(links songlink.SongLinks) []sharePlatformRowSpec {
	var universal *songlink.PlatformLink
	if strings.TrimSpace(links.PageURL) != "" {
		universal = &songlink.PlatformLink{URL: links.PageURL}
	}
	return []sharePlatformRowSpec{
		{platform: "spotify", name: "Spotify", icon: "spotify", iconColor: color.NRGBA{R: 0x1D, G: 0xB9, B: 0x54, A: 0xFF}, link: links.Spotify},
		{platform: "appleMusic", name: "Apple Music", icon: "apple", iconColor: color.NRGBA{R: 0xFA, G: 0x2D, B: 0x55, A: 0xFF}, link: links.AppleMusic},
		{platform: "youtubeMusic", name: "YouTube Music", icon: "youtube", iconColor: color.NRGBA{R: 0xFF, G: 0x00, B: 0x00, A: 0xFF}, link: links.YouTubeMusic},
		{platform: "deezer", name: "Deezer", icon: "deezer", iconColor: color.NRGBA{R: 0xA2, G: 0x38, B: 0xFF, A: 0xFF}, link: links.Deezer},
		{platform: "yandex", name: "Yandex Music", icon: "yandex", iconColor: color.NRGBA{R: 0xFF, G: 0x3B, B: 0x30, A: 0xFF}, link: links.Yandex},
		{platform: "universal", name: "Universal Link", icon: "universal", iconColor: color.NRGBA{R: 0x0A, G: 0x84, B: 0xFF, A: 0xFF}, link: universal},
	}
}

func (u *UI) prepareShareModal() {
	u.trackMenuOpen = false
	u.albumMenuOpen = false
	u.artistMenuOpen = false
	u.serverMenuOpen = false
	u.tunerOpen = false
	u.closePlaylistModals()
	u.shareOpen = true
	u.shareCopiedPlatform = ""
	if u.scrolls != nil {
		if st := u.scrolls["sharemodal:scroll"]; st != nil {
			st.offset = 0
			st.target = 0
		}
	}
}

func (u *UI) openShareModal(song subsonic.Song) {
	if song.ID == "" && strings.TrimSpace(song.Title) == "" {
		return
	}
	u.prepareShareModal()
	u.shareKind = "song"
	u.shareSong = song
	u.shareAlbum = subsonic.Album{}
	u.shareArtist = subsonic.Artist{}
	if u.core != nil {
		u.core.ShareSong(song)
	}
}

func (u *UI) openShareAlbumModal(album subsonic.Album) {
	if album.ID == "" && strings.TrimSpace(album.Name) == "" {
		return
	}
	u.prepareShareModal()
	u.shareKind = "album"
	u.shareAlbum = album
	u.shareSong = subsonic.Song{}
	u.shareArtist = subsonic.Artist{}
	if u.core != nil {
		u.core.ShareAlbum(album)
	}
}

func (u *UI) openShareArtistModal(artist subsonic.Artist) {
	if artist.ID == "" && strings.TrimSpace(artist.Name) == "" {
		return
	}
	u.prepareShareModal()
	u.shareKind = "artist"
	u.shareArtist = artist
	u.shareSong = subsonic.Song{}
	u.shareAlbum = subsonic.Album{}
	if u.core != nil {
		u.core.ShareArtist(artist)
	}
}

func (u *UI) closeShareModal() {
	u.shareOpen = false
	u.shareKind = ""
	u.shareSong = subsonic.Song{}
	u.shareAlbum = subsonic.Album{}
	u.shareArtist = subsonic.Artist{}
	u.shareCopiedPlatform = ""
}

func sharePlatformIconAsset(icon string) string {
	switch icon {
	case "spotify":
		return "share/spotify.png"
	case "apple":
		return "share/applemusic.png"
	case "youtube":
		return "share/youtubemusic.png"
	case "deezer":
		return "share/deezer.png"
	case "yandex":
		return "share/yandexmusic.png"
	case "universal":
		return "share/universal.png"
	default:
		return ""
	}
}

func (u *UI) drawSharePlatformIcon(g layout.Context, r image.Rectangle, icon string, alpha float32) {
	if r.Dx() <= 0 || r.Dy() <= 0 || alpha <= 0.002 {
		return
	}
	e := u.images.embeddedAsset(sharePlatformIconAsset(icon))
	if e == nil {
		return
	}
	if alpha < 0.999 {
		stack := paint.PushOpacity(g.Ops, clampF(alpha, 0, 1))
		defer stack.Pop()
	}
	withRect(g, r, func(ig layout.Context) layout.Dimensions {
		size := r.Size()
		scale := f32.Affine2D{}.Scale(f32.Point{}, f32.Pt(
			float32(size.X)/float32(maxInt(1, e.size.X)),
			float32(size.Y)/float32(maxInt(1, e.size.Y)),
		))
		tr := op.Affine(scale).Push(ig.Ops)
		e.op.Add(ig.Ops)
		paint.PaintOp{}.Add(ig.Ops)
		tr.Pop()
		return layout.Dimensions{Size: size}
	})
}

func drawShareCopyIcon(g layout.Context, r image.Rectangle, copied bool, tint color.NRGBA) {
	if copied {
		fillMenuEllipse(g, r, color.NRGBA{R: 0x2F, G: 0xC8, B: 0x5B, A: 0xFF})
		check := image.Rect(r.Min.X+r.Dx()*22/100, r.Min.Y+r.Dy()*22/100, r.Min.X+r.Dx()*78/100, r.Min.Y+r.Dy()*78/100)
		drawSettingsCheck(g, check, color.NRGBA{R: 0xFF, G: 0xFF, B: 0xFF, A: 0xFF})
		return
	}
	w := float32(maxInt(1, g.Dp(unit.Dp(1.5))))
	bx, by := float32(r.Min.X), float32(r.Min.Y)
	bw, bh := float32(r.Dx()), float32(r.Dy())
	pt := func(nx, ny float32) f32.Point { return f32.Pt(bx+nx*bw, by+ny*bh) }
	// Front sheet and the top-left edge of the sheet behind it.
	radius := maxInt(2, g.Dp(unit.Dp(2)))
	strokeRRect(g, image.Rect(int(bx+bw*0.30), int(by+bh*0.30), int(bx+bw*0.90), int(by+bh*0.90)), radius, w, tint)
	strokeMenuPath(g, w, tint, func(p *clip.Path) {
		p.MoveTo(pt(0.10, 0.60))
		p.LineTo(pt(0.10, 0.22))
		p.QuadTo(pt(0.10, 0.10), pt(0.22, 0.10))
		p.LineTo(pt(0.58, 0.10))
		p.QuadTo(pt(0.70, 0.10), pt(0.70, 0.22))
		p.LineTo(pt(0.70, 0.40))
	})
}

func (u *UI) drawShareLinkRow(g layout.Context, rowX, rowW, rowY, rowH int, spec sharePlatformRowSpec, th uiTheme) {
	disabled := spec.link == nil
	rowRect := image.Rect(rowX, rowY, rowX+rowW, rowY+rowH)
	keyOpen := "share:open:" + spec.platform
	keyCopy := "share:copy:" + spec.platform
	nestedCopy := false
	drawContent := func(dg layout.Context) layout.Dimensions {
		hover := float32(0)
		if !disabled {
			hover = u.clickState(keyOpen).hoverT()
		}
		fillRRect(dg, image.Rect(0, 0, rowW, rowH), dg.Dp(unit.Dp(12)), surfaceA(0x0E))
		if hover > 0.001 {
			fillHoverRRect(dg, image.Rect(0, 0, rowW, rowH), dg.Dp(unit.Dp(12)), hoverA(0x0C), hover)
		}
		iconAlpha := float32(1)
		nameCol := colText
		subCol := colMuted
		if disabled {
			iconAlpha = 0.38
			nameCol = withAlpha(nameCol, 0x66)
			subCol = withAlpha(subCol, 0x88)
		}
		iconSize := dg.Dp(unit.Dp(28))
		iconX := dg.Dp(unit.Dp(16))
		iconY := (rowH - iconSize) / 2
		u.drawSharePlatformIcon(dg, image.Rect(iconX, iconY, iconX+iconSize, iconY+iconSize), spec.icon, iconAlpha)
		textLeft := iconX + iconSize + dg.Dp(unit.Dp(14))
		copySize := dg.Dp(unit.Dp(32))
		rightReserve := dg.Dp(unit.Dp(48))
		if disabled {
			rightReserve = dg.Dp(unit.Dp(112))
		}
		textRight := rowW - dg.Dp(unit.Dp(12)) - rightReserve
		if textRight < textLeft+24 {
			textRight = textLeft + 24
		}
		hasSubtitle := spec.link != nil && spec.link.IsSearch
		if hasSubtitle {
			u.drawTextRow(dg, image.Rect(textLeft, dg.Dp(unit.Dp(8)), textRight, dg.Dp(unit.Dp(31))), i18n.T(spec.name), textOptions{size: 14, color: nameCol})
			u.drawTextRow(dg, image.Rect(textLeft, dg.Dp(unit.Dp(29)), textRight, dg.Dp(unit.Dp(49))), i18n.T("Opens a search"), textOptions{size: 11, color: subCol})
		} else {
			u.drawTextRow(dg, image.Rect(textLeft, 0, textRight, rowH), i18n.T(spec.name), textOptions{size: 14, color: nameCol})
		}
		if disabled {
			u.drawTextRow(dg, image.Rect(rowW-dg.Dp(unit.Dp(108)), 0, rowW-dg.Dp(unit.Dp(16)), rowH), i18n.T("Not available"), textOptions{size: 12, color: subCol, align: text.End})
			return layout.Dimensions{Size: image.Pt(rowW, rowH)}
		}
		copyX := rowW - dg.Dp(unit.Dp(12)) - copySize
		copyY := (rowH - copySize) / 2
		withRect(dg, image.Rect(copyX, copyY, copyX+copySize, copyY+copySize), func(cg layout.Context) layout.Dimensions {
			copied := u.shareCopiedPlatform == spec.platform
			_, c := u.clickable(cg, keyCopy, func(bg layout.Context) layout.Dimensions {
				iconSize := bg.Dp(unit.Dp(19))
				iconRect := image.Rect((copySize-iconSize)/2, (copySize-iconSize)/2, (copySize+iconSize)/2, (copySize+iconSize)/2)
				tint := th.accent
				if copied {
					drawShareCopyIcon(bg, iconRect, true, tint)
				} else {
					drawShareCopyIcon(bg, iconRect, false, tint)
				}
				return layout.Dimensions{Size: image.Pt(copySize, copySize)}
			}, func(bg layout.Context, sz image.Point, c *clickArea) {
				fillHoverRRect(bg, image.Rectangle{Max: sz}, sz.Y/2, hoverA(0x14), c.hoverT())
			})
			if c.clicked {
				nestedCopy = true
				if u.core != nil {
					u.core.SetClipboard(spec.link.URL)
					u.core.SetNote("Link copied")
				}
				u.shareCopiedPlatform = spec.platform
			}
			return layout.Dimensions{Size: image.Pt(copySize, copySize)}
		})
		return layout.Dimensions{Size: image.Pt(rowW, rowH)}
	}
	if disabled {
		withRect(g, rowRect, func(rg layout.Context) layout.Dimensions {
			drawContent(rg)
			return layout.Dimensions{Size: image.Pt(rowW, rowH)}
		})
		return
	}
	withRect(g, rowRect, func(rg layout.Context) layout.Dimensions {
		_, c := u.clickable(rg, keyOpen, drawContent, nil)
		if c.clicked && !nestedCopy && spec.link != nil && u.core != nil {
			_ = u.core.OpenURL(spec.link.URL)
		}
		return layout.Dimensions{Size: image.Pt(rowW, rowH)}
	})
}

func (u *UI) drawShareLinks(cg layout.Context, links songlink.SongLinks, th uiTheme, includeUniversal bool) layout.Dimensions {
	cw := cg.Constraints.Max.X
	if cw <= 0 {
		cw = cg.Constraints.Min.X
	}
	if cw <= 0 {
		cw = 400
	}
	padX := cg.Dp(unit.Dp(16))
	rowW := cw - 2*padX
	if rowW < 120 {
		rowW = cw
		padX = 0
	}
	rowH := cg.Dp(unit.Dp(56))
	gap := cg.Dp(unit.Dp(8))
	dividerH := cg.Dp(unit.Dp(17))
	rows := sharePlatformRows(links)
	y := cg.Dp(unit.Dp(4))
	for i := 0; i < 5 && i < len(rows); i++ {
		u.drawShareLinkRow(cg, padX, rowW, y, rowH, rows[i], th)
		y += rowH + gap
	}
	if includeUniversal {
		// Divider before the Universal Link row.
		divY := y - gap + dividerH/2
		fillRect(cg, image.Rect(padX+cg.Dp(unit.Dp(4)), divY, cw-padX-cg.Dp(unit.Dp(4)), divY+1), surfaceA(0x18))
		y += dividerH
		if len(rows) > 5 {
			u.drawShareLinkRow(cg, padX, rowW, y, rowH, rows[5], th)
			y += rowH
		}
	}
	return layout.Dimensions{Size: image.Pt(cw, y+cg.Dp(unit.Dp(6)))}
}

func shareStateMatches(state appcore.ShareState, kind, targetID string) bool {
	if kind == "song" && state.SongID != "" && state.SongID == targetID {
		return true
	}
	return state.Kind == kind && state.TargetID == targetID
}

func (u *UI) drawShareModal(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	if !u.shareOpen {
		return
	}
	kind := u.shareKind
	if kind == "" {
		kind = "song"
	}
	targetID := u.shareSong.ID
	switch kind {
	case "album":
		targetID = u.shareAlbum.ID
	case "artist":
		targetID = u.shareArtist.ID
	default:
		kind = "song"
	}
	u.drawScrim(gtx, W, H, 0.55)
	u.drawModalBackdrop(gtx, "sharemodal:backdrop", W, H, func() { u.closeShareModal() })

	pw := gtx.Dp(unit.Dp(460))
	phDP := unit.Dp(540)
	if kind != "song" {
		phDP = unit.Dp(450)
	}
	ph := gtx.Dp(phDP)
	rect := modalRect(W, H, pw, ph)
	u.modalPanel(gtx, "sharemodal:panel", rect, func(pg layout.Context) {
		pw, ph := rect.Dx(), rect.Dy()
		pad := pg.Dp(unit.Dp(18))
		titleH := pg.Dp(unit.Dp(40))
		u.drawTextRow(pg, image.Rect(pad, 0, pw-pad, titleH), i18n.T("Share"), textOptions{size: 18, color: colText, bold: true, align: text.Middle})
		btnH := pg.Dp(unit.Dp(36))
		footerY := ph - pad - btnH
		bodyTop := titleH
		bodyBottom := footerY - pg.Dp(unit.Dp(8))
		loading := snap.Share.Loading || !shareStateMatches(snap.Share, kind, targetID)
		if loading {
			u.drawTextRow(pg, image.Rect(pad, bodyTop, pw-pad, bodyBottom), i18n.T("Finding links..."), textOptions{size: 14, color: colTextDim, align: text.Middle})
		} else if bodyBottom > bodyTop {
			bodyRect := image.Rect(0, bodyTop, pw, bodyBottom)
			withRect(pg, bodyRect, func(bg layout.Context) layout.Dimensions {
				u.scrollArea(bg, "sharemodal:scroll", func(cg layout.Context) layout.Dimensions {
					return u.drawShareLinks(cg, snap.Share.Links, th, kind == "song")
				})
				return layout.Dimensions{Size: bodyRect.Size()}
			})
		}
		doneW := pg.Dp(unit.Dp(88))
		if maxW := pw - 2*pad; doneW > maxW {
			doneW = maxW
		}
		if doneW > 0 {
			doneX := pw - pad - doneW
			withRect(pg, image.Rect(doneX, footerY, doneX+doneW, footerY+btnH), func(b layout.Context) layout.Dimensions {
				u.button(b, "sharemodal:done", buttonSpec{Label: i18n.T("Done"), W: doneW, H: btnH, Accent: true}, th, func() {
					u.closeShareModal()
				})
				return layout.Dimensions{Size: image.Pt(doneW, btnH)}
			})
		}
	})
}
