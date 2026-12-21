package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"sort"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/playback"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/f32"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/text"
	"gioui.org/unit"
)

func volumeFromSlider(pos float64) float64 {
	return appcore.VolumeGainFromPercent(clamp01(pos / 100))
}

func sliderFromVolume(gain float64) float64 {
	return appcore.VolumePercentFromGain(gain) * 100
}

func (u *UI) placedButton(gtx layout.Context, key string, r image.Rectangle, spec buttonSpec, th uiTheme, fn func()) {
	withRect(gtx, r, func(g layout.Context) layout.Dimensions {
		u.button(g, key, spec, th, fn)
		return layout.Dimensions{Size: r.Size()}
	})
}

func (u *UI) toggleQueue() {
	u.queueOpen = !u.queueOpen
	if u.queueOpen {
		u.lyricsOpen = false
	}
	u.serverMenuOpen = false
	u.trackMenuOpen = false
	u.tunerOpen = false
}

func (u *UI) toggleLyrics() {
	u.lyricsOpen = !u.lyricsOpen
	if u.lyricsOpen {
		u.queueOpen = false
		u.core.EnsureLyrics()
	}
	u.serverMenuOpen = false
	u.trackMenuOpen = false
	u.tunerOpen = false
}

func (u *UI) drawPlayerBar(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	prevLight := lightThemeActive
	applyThemePalette(false)
	defer applyThemePalette(prevLight)
	// The floor of the window: a near-opaque black wash with a hairline top edge.
	fillRect(gtx, image.Rect(0, 0, W, H), color.NRGBA{R: 0x11, G: 0x11, B: 0x11, A: 0xFA})
	fillRect(gtx, image.Rect(0, 0, W, 1), whiteA(0x18))

	pad := gtx.Dp(unit.Dp(22))
	showText := W >= gtx.Dp(unit.Dp(900))
	showVolume := W >= gtx.Dp(unit.Dp(1080))
	flank := gtx.Dp(unit.Dp(336))
	if W < gtx.Dp(unit.Dp(1180)) {
		flank = gtx.Dp(unit.Dp(220))
	}
	if W < gtx.Dp(unit.Dp(940)) {
		flank = gtx.Dp(unit.Dp(104))
		showText = false
	}
	if W < gtx.Dp(unit.Dp(800)) {
		flank = gtx.Dp(unit.Dp(84))
	}
	if 2*flank+2*pad+gtx.Dp(unit.Dp(320)) > W {
		flank = maxInt(gtx.Dp(unit.Dp(84)), (W-gtx.Dp(unit.Dp(360)))/2)
	}

	// --- Left: artwork, title/artist, favourite ---
	coverSize := gtx.Dp(unit.Dp(72))
	if coverSize > H-gtx.Dp(unit.Dp(16)) {
		coverSize = maxInt(gtx.Dp(unit.Dp(44)), H-gtx.Dp(unit.Dp(16)))
	}
	infoW := flank
	if !showText {
		infoW = minInt(flank, coverSize+8)
	}
	withRect(gtx, image.Rect(pad, 0, pad+infoW, H), func(g layout.Context) layout.Dimensions {
		song := snap.CurrentSong
		title := i18n.T("Nothing playing")
		artist := i18n.T("Pick a track to start listening")
		coverTitle, coverKey, coverID := appDisplayName, appDisplayName, ""
		if song != nil {
			title = song.Title
			if title == "" {
				title = i18n.T("Unknown title")
			}
			artist = song.Artist
			if artist == "" {
				artist = i18n.T("Unknown artist")
			}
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
		cy := (H - coverSize) / 2
		fillRRect(g, image.Rect(2, cy+3, coverSize+2, cy+coverSize+3), gtx.Dp(unit.Dp(10)), color.NRGBA{R: 0, G: 0, B: 0, A: 0x50})
		if song != nil {
			withRect(g, image.Rect(0, cy, coverSize, cy+coverSize), func(cg layout.Context) layout.Dimensions {
				_, c := u.clickable(cg, "bar:cover", func(ig layout.Context) layout.Dimensions {
					u.drawCover(ig, coverTitle, coverKey, coverID, coverSize, gtx.Dp(unit.Dp(9)))
					return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
				}, nil)
				if c.rightClicked {
					u.openTrackMenu(*song)
				}
				if c.clicked {
					if u.nowPlayingOpen {
						u.nowPlayingOpen = false
					} else {
						u.nowPlayingOpen = true
						u.core.EnsureLyrics()
					}
				}
				return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
			})
		} else {
			withRect(g, image.Rect(0, cy, coverSize, cy+coverSize), func(cg layout.Context) layout.Dimensions {
				u.drawCover(cg, coverTitle, coverKey, coverID, coverSize, gtx.Dp(unit.Dp(9)))
				return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
			})
		}
		if showText {
			tx := coverSize + gtx.Dp(unit.Dp(14))
			heartSize := 26
			heartGap := gtx.Dp(unit.Dp(10))
			maxTextW := infoW - tx - heartGap - heartSize - gtx.Dp(unit.Dp(2))
			if maxTextW > gtx.Dp(unit.Dp(200)) {
				maxTextW = gtx.Dp(unit.Dp(200))
			}
			if maxTextW < 0 {
				maxTextW = 0
			}
			artistDisplay := artist
			if song != nil {
				refs := u.songArtistRefs(*song, snap)
				if len(refs) == 0 {
					artistDisplay = i18n.T("Unknown artist")
				} else {
					names := make([]string, 0, len(refs))
					for _, ref := range refs {
						if ref.Name != "" {
							names = append(names, ref.Name)
						}
					}
					if len(names) == 0 {
						artistDisplay = i18n.T("Unknown artist")
					} else {
						artistDisplay = strings.Join(names, "; ")
					}
				}
			}
			titleOpt := textOptions{size: 15, color: colText, bold: true, maxLines: 1, truncate: true}
			artistMeasureOpt := textOptions{size: 13, color: colTextDim, maxLines: 1, truncate: true}
			titleW := u.measureTextExtent(g, title, maxTextW, titleOpt).X
			if titleW <= 0 || titleW > maxTextW {
				titleW = maxTextW
			}
			artistW := u.measureTextExtent(g, artistDisplay, maxTextW, artistMeasureOpt).X
			if artistW < 0 || artistW > maxTextW {
				artistW = maxTextW
			}
			textW := maxInt(titleW, artistW)
			minTextW := gtx.Dp(unit.Dp(24))
			if textW < minTextW {
				textW = minInt(maxTextW, minTextW)
			}
			titleY0 := H/2 - gtx.Sp(15)
			titleY1 := H/2 + gtx.Sp(2)
			if song != nil && titleW > 0 {
				titleRect := image.Rect(tx, titleY0, tx+titleW, titleY1)
				withRect(g, titleRect, func(tg layout.Context) layout.Dimensions {
					_, c := u.clickable(tg, "bar:title", func(ig layout.Context) layout.Dimensions {
						col := hoverMix(colText, th.accent, u.clickState("bar:title").hoverT())
						u.drawTextRow(ig, image.Rect(0, 0, titleRect.Dx(), titleRect.Dy()), title, textOptions{size: 15, color: col, bold: true})
						return layout.Dimensions{Size: titleRect.Size()}
					}, nil)
					if c.rightClicked {
						u.openTrackMenu(*song)
					}
					if c.clicked {
						u.openSongAlbum(*song)
					}
					return layout.Dimensions{Size: titleRect.Size()}
				})
			} else {
				u.drawTextRow(g, image.Rect(tx, titleY0, tx+maxInt(textW, titleW), titleY1), title, textOptions{size: 15, color: colText, bold: true, maxLines: 1, truncate: true})
			}
			artistRect := image.Rect(tx, H/2+gtx.Sp(3), tx+textW, H/2+gtx.Sp(21))
			if song != nil {
				u.drawArtistLine(g, "bar:now:artists", u.songArtistRefs(*song, snap), artistRect, 13, colTextDim, th.accent)
			} else {
				u.drawTextRow(g, artistRect, artist, textOptions{size: 13, color: colTextDim, maxLines: 1, truncate: true})
			}
			hx := tx + textW + heartGap
			if hx+heartSize > infoW {
				hx = infoW - heartSize
			}
			if hx >= tx && hx+heartSize <= infoW {
				withRect(g, image.Rect(hx, (H-heartSize)/2, hx+heartSize, (H+heartSize)/2), func(hg layout.Context) layout.Dimensions {
					starred := false
					if song != nil {
						if v, ok := snap.FavOverrides[song.ID]; ok {
							starred = v
						} else {
							starred = song.Starred != ""
						}
					}
					tint := colTextDim
					if starred {
						tint = th.accent
					}
					_, hc := u.clickable(hg, "bar:fav", func(fg layout.Context) layout.Dimensions {
						if starred {
							hr := image.Rect((heartSize-16)/2, (heartSize-16)/2, (heartSize+16)/2, (heartSize+16)/2)
							drawHeartFilled(fg, hr, tint)
						} else {
							u.drawIconTintCentered(fg, image.Rect(0, 0, heartSize, heartSize), "heart", 16, tint)
						}
						return layout.Dimensions{Size: image.Pt(heartSize, heartSize)}
					}, func(fg layout.Context, sz image.Point, c *clickArea) {
						fillHoverRRect(fg, image.Rectangle{Max: sz}, heartSize/2, hoverA(0x14), c.hoverT())
					})
					if hc.clicked && song != nil && song.ID != "" {
						u.core.ToggleFavorite(*song)
					}
					return layout.Dimensions{Size: image.Pt(heartSize, heartSize)}
				})
			}
		}
		return layout.Dimensions{Size: image.Pt(infoW, H)}
	})
	// --- Centre: transport + scrubber ---
	centerX := pad + flank + gtx.Dp(unit.Dp(16))
	centerW := W - 2*(pad+flank+gtx.Dp(unit.Dp(16)))
	if centerW < gtx.Dp(unit.Dp(260)) {
		centerW = gtx.Dp(unit.Dp(260))
		centerX = (W - centerW) / 2
	}
	if centerW > gtx.Dp(unit.Dp(760)) {
		centerW = gtx.Dp(unit.Dp(760))
		centerX = (W - centerW) / 2
	}
	btnSize := gtx.Dp(unit.Dp(30))
	playSize := gtx.Dp(unit.Dp(36))
	gap := gtx.Dp(unit.Dp(20))
	totalBtns := btnSize*4 + playSize + gap*4
	bx := centerX + (centerW-totalBtns)/2
	totalH := playSize + gtx.Dp(unit.Dp(8)) + gtx.Dp(unit.Dp(22))
	startY := (H - totalH) / 2
	by := startY + (playSize-btnSize)/2

	iconBtn := func(key, icon string, active bool, tintActive color.NRGBA, fn func()) {
		tint := colTextDim
		if active {
			tint = tintActive
		}
		spec := buttonSpec{Icon: icon, IconSize: 18, W: btnSize, H: btnSize, Flat: true, HasIconTint: true, IconTint: tint}
		u.placedButton(gtx, key, image.Rect(bx, by, bx+btnSize, by+btnSize), spec, th, fn)
		bx += btnSize + gap
	}
	iconBtn("player:shuffle", "shuffle", snap.Shuffle, th.accent, func() { u.core.ToggleShuffle() })
	iconBtn("player:prev", "prev", false, th.accent, func() { u.core.PrevTrack() })

	playIcon := "play"
	if snap.Playing {
		playIcon = "pause"
	}
	playDisabled := snap.CurrentSong == nil && len(snap.Queue) == 0
	playBg := colText
	playFg := colBase
	if playDisabled {
		playBg.A = 0x66
		playFg.A = 0x80
	}
	playSpec := buttonSpec{Icon: playIcon, IconSize: 18, W: playSize, H: playSize, Round: true, HasBgColor: true, BgColor: playBg, HasIconTint: true, IconTint: playFg}
	u.placedButton(gtx, "player:play", image.Rect(bx, startY, bx+playSize, startY+playSize), playSpec, th, func() { u.core.TogglePlay() })
	bx += playSize + gap

	iconBtn("player:next", "next", false, th.accent, func() { u.core.NextTrack() })
	repeatIcon := "repeat"
	if snap.Repeat == playback.RepeatOne {
		repeatIcon = "repeat-one"
	}
	iconBtn("player:repeat", repeatIcon, snap.Repeat != playback.RepeatOff, th.accent, func() { u.core.CycleRepeat() })

	// Scrubber: elapsed left, time remaining right.
	scrubY := startY + playSize + gtx.Dp(unit.Dp(8))
	scrubH := gtx.Dp(unit.Dp(22))
	timeW := gtx.Dp(unit.Dp(44))
	posMS := snap.PositionMS
	durMS := snap.DurationMS
	if durMS <= 0 && snap.CurrentSong != nil {
		durMS = int64(snap.CurrentSong.Duration) * 1000
	}
	remaining := durMS - posMS
	if remaining < 0 {
		remaining = 0
	}
	withRect(gtx, image.Rect(centerX, scrubY, centerX+timeW, scrubY+scrubH), func(g layout.Context) layout.Dimensions {
		u.drawTextRow(g, image.Rect(0, 0, timeW, scrubH), formatMillis(posMS), textOptions{size: 12, color: colTextDim, align: text.End})
		return layout.Dimensions{Size: image.Pt(timeW, scrubH)}
	})
	sliderX := centerX + timeW + gtx.Dp(unit.Dp(10))
	sliderW := centerW - 2*timeW - gtx.Dp(unit.Dp(20))
	if sliderW > 10 {
		withRect(gtx, image.Rect(sliderX, scrubY, sliderX+sliderW, scrubY+scrubH), func(g layout.Context) layout.Dimensions {
			u.drawSlider(g, "player:progress", sliderW, scrubH, float32(snap.Fraction), th, snap.CurrentSong != nil, nil, func(f float32) {
				u.core.SeekFraction(float64(f))
			})
			return layout.Dimensions{Size: image.Pt(sliderW, scrubH)}
		})
	}
	withRect(gtx, image.Rect(centerX+centerW-timeW, scrubY, centerX+centerW, scrubY+scrubH), func(g layout.Context) layout.Dimensions {
		u.drawTextRow(g, image.Rect(0, 0, timeW, scrubH), "-"+formatMillis(remaining), textOptions{size: 12, color: colTextDim})
		return layout.Dimensions{Size: image.Pt(timeW, scrubH)}
	})

	// --- Right: lyrics, queue, fullscreen, volume ---
	rightX := W - pad - flank
	volumeW := gtx.Dp(unit.Dp(122))
	volumeShown := showVolume && flank > volumeW+gtx.Dp(unit.Dp(130))
	rightBtn := gtx.Dp(unit.Dp(34))
	rightGap := gtx.Dp(unit.Dp(8))
	icons := []struct {
		key    string
		icon   string
		active bool
		fn     func()
	}{
		{"player:lyrics", "lyrics", u.lyricsOpen || u.nowPlayingOpen, func() { u.toggleLyrics() }},
		{"player:tuner", "tuner", u.tunerOpen || snap.PitchSemitones != 0, func() {
			if snap.CurrentSong == nil {
				return
			}
			u.tunerOpen = !u.tunerOpen
			if u.tunerOpen {
				u.serverMenuOpen = false
				u.trackMenuOpen = false
				u.suggestHidden = true
				u.suggestions = nil
			}
		}},
		{"player:queue", "queue", u.queueOpen, func() { u.toggleQueue() }},
		{"player:fullscreen", "fullscreen", u.nowPlayingOpen, func() {
			if u.nowPlayingOpen {
				u.nowPlayingOpen = false
				return
			}
			if snap.CurrentSong == nil {
				return
			}
			u.nowPlayingOpen = true
			u.core.EnsureLyrics()
		}},
	}
	groupW := len(icons)*rightBtn + (len(icons)-1)*rightGap
	if volumeShown {
		groupW += volumeW + gtx.Dp(unit.Dp(12))
	}
	gx := rightX + flank - groupW
	gy := (H - rightBtn) / 2
	for i, it := range icons {
		tint := colTextDim
		if it.active {
			tint = th.accent
		}
		btnRect := image.Rect(gx, gy, gx+rightBtn, gy+rightBtn)
		if it.key == "player:tuner" {
			u.tunerButtonRect = btnRect.Add(u.playerBarRect.Min)
		}
		u.placedButton(gtx, it.key, btnRect, buttonSpec{Icon: it.icon, IconSize: 19, W: rightBtn, H: rightBtn, Flat: true, HasIconTint: true, IconTint: tint}, th, it.fn)
		gx += rightBtn
		if i != len(icons)-1 {
			gx += rightGap
		}
	}
	if volumeShown {
		gx += gtx.Dp(unit.Dp(12))
		withRect(gtx, image.Rect(gx, 0, gx+volumeW, H), func(g layout.Context) layout.Dimensions {
			u.drawVolumeControl(g, "player:volume", snap, th, volumeW, H)
			return layout.Dimensions{Size: image.Pt(volumeW, H)}
		})
	}
}

func (u *UI) drawVolumeControl(gtx layout.Context, key string, snap appcore.Snapshot, th uiTheme, W, H int) {
	iconSize := 15
	sliderH := gtx.Dp(unit.Dp(26))
	iconY := (H - iconSize) / 2
	u.drawIconTintAt(gtx, 0, iconY, "volume", iconSize, colTextDim)
	sx := iconSize + gtx.Dp(unit.Dp(7))
	sw := W - sx
	if sw < 20 {
		sw = 20
	}
	withRect(gtx, image.Rect(sx, (H-sliderH)/2, sx+sw, (H+sliderH)/2), func(g layout.Context) layout.Dimensions {
		val := float32(sliderFromVolume(snap.UserVolume) / 100)
		u.drawSlider(g, key, sw, sliderH, val, th, true, func(f float32) {
			u.core.SetUserVolume(volumeFromSlider(float64(f) * 100))
		}, func(f float32) {
			u.core.SetUserVolume(volumeFromSlider(float64(f) * 100))
		})
		return layout.Dimensions{Size: image.Pt(sw, sliderH)}
	})
}

// --- Right pane: Queue / Lyrics ---

func (u *UI) drawRightPane(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	// A pane of the window, like the sidebar: translucent black over the same background.
	fillRect(gtx, image.Rect(0, 0, W, H), color.NRGBA{R: 0, G: 0, B: 0, A: 0x38})
	fillRect(gtx, image.Rect(0, 0, 1, H), surfaceA(0x12))

	dp := func(v float32) int { return gtx.Dp(unit.Dp(v)) }
	topPad := dp(58)
	title := i18n.T("Up Next")
	if u.lyricsOpen {
		title = i18n.T("Lyrics")
	}
	u.drawTextAt(gtx, dp(20), topPad-dp(4), title, textOptions{size: 46, color: colText, heading: true})

	// Circular close button, top-right.
	closeSize := dp(30)
	closeX := W - dp(18) - closeSize
	closeY := topPad + dp(4)
	withRect(gtx, image.Rect(closeX, closeY, closeX+closeSize, closeY+closeSize), func(g layout.Context) layout.Dimensions {
		_, c := u.clickable(g, "pane:close", func(ig layout.Context) layout.Dimensions {
			u.drawIconTintCentered(ig, image.Rect(0, 0, closeSize, closeSize), "close", 13, colTextDim)
			return layout.Dimensions{Size: image.Pt(closeSize, closeSize)}
		}, func(ig layout.Context, size image.Point, c *clickArea) {
			alpha := lerpByte(0x14, 0x24, c.hoverT())
			fillRRect(ig, image.Rectangle{Max: size}, closeSize/2, surfaceA(alpha))
		})
		if c.clicked {
			if u.lyricsOpen {
				u.lyricsOpen = false
			} else {
				u.queueOpen = false
			}
		}
		return layout.Dimensions{Size: image.Pt(closeSize, closeSize)}
	})

	headerH := topPad + dp(56)
	if u.queueOpen {
		// Quiet section controls: shuffle and repeat, right aligned under the title.
		ctrlSize := dp(26)
		cx := W - dp(16) - ctrlSize
		cy := topPad + dp(44)
		repeatIcon := "repeat"
		if snap.Repeat == playback.RepeatOne {
			repeatIcon = "repeat-one"
		}
		repTint := colTextDim
		if snap.Repeat != playback.RepeatOff {
			repTint = th.accent
		}
		u.placedButton(gtx, "pane:repeat", image.Rect(cx, cy, cx+ctrlSize, cy+ctrlSize), buttonSpec{Icon: repeatIcon, IconSize: 15, W: ctrlSize, H: ctrlSize, Flat: true, HasIconTint: true, IconTint: repTint}, th, func() { u.core.CycleRepeat() })
		cx -= ctrlSize + dp(2)
		shufTint := colTextDim
		if snap.Shuffle {
			shufTint = th.accent
		}
		u.placedButton(gtx, "pane:shuffle", image.Rect(cx, cy, cx+ctrlSize, cy+ctrlSize), buttonSpec{Icon: "shuffle", IconSize: 15, W: ctrlSize, H: ctrlSize, Flat: true, HasIconTint: true, IconTint: shufTint}, th, func() { u.core.ToggleShuffle() })
		headerH = cy + ctrlSize + dp(8)
	} else {
		headerH = topPad + dp(54)
	}
	contentRect := image.Rect(0, headerH, W, H)
	if contentRect.Dy() <= 0 {
		return
	}
	withRect(gtx, contentRect, func(g layout.Context) layout.Dimensions {
		ch := contentRect.Dy()
		if u.lyricsOpen {
			u.lyricsView(g, snap, th, "pane:lyrics", W, ch, true)
		} else {
			u.queuePaneContent(g, snap, th, W, ch)
		}
		return layout.Dimensions{Size: image.Pt(W, ch)}
	})
}

const virtualListBufferRows = 4

func queueVisibleRange(total, off, viewportH, rowH, buffer int) (start, end int) {
	return visibleItemRange(total, 0, rowH, off, viewportH, buffer)
}

func (u *UI) queuePaneContent(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	songs := snap.Queue
	if len(songs) == 0 {
		u.scrollArea(gtx, "pane:queue", func(gtx layout.Context) layout.Dimensions {
			return layout.Inset{Top: unit.Dp(2), Left: unit.Dp(10), Right: unit.Dp(10), Bottom: unit.Dp(14)}.Layout(gtx, func(g layout.Context) layout.Dimensions {
				return u.fullWidth(g, func(g layout.Context) layout.Dimensions {
					inner := g
					inner.Constraints = layout.Constraints{Min: image.Pt(g.Constraints.Max.X, H), Max: image.Pt(g.Constraints.Max.X, H)}
					u.drawText(inner, i18n.T("The queue is empty. Play an album or a song to fill it."), textOptions{size: 15, color: colTextDim, align: text.Middle, wrapWords: true})
					return layout.Dimensions{Size: image.Pt(g.Constraints.Max.X, H)}
				})
			})
		})
		return
	}
	rowH := gtxDp(gtx, 64)
	topPad := gtxDp(gtx, 2)
	leftPad := gtxDp(gtx, 10)
	rightPad := gtxDp(gtx, 10)
	bottomPad := gtxDp(gtx, 14)
	display := playback.DisplayOrder(len(songs), snap.QueuePos)
	u.virtualScrollArea(gtx, "pane:queue",
		func(contentW, viewportH int) int {
			return topPad + len(display)*rowH + bottomPad
		},
		func(g layout.Context, off, contentW, viewportH int) {
			innerW := contentW - leftPad - rightPad
			if innerW < 1 {
				innerW = contentW
			}
			start, end := queueVisibleRange(len(display), off-topPad, viewportH, rowH, virtualListBufferRows)
			for row := start; row < end; row++ {
				songsIdx := display[row]
				sg := songs[songsIdx]
				y := topPad + row*rowH
				withRect(g, image.Rect(leftPad, y, leftPad+innerW, y+rowH), func(rg layout.Context) layout.Dimensions {
					u.queueRow(rg, queueRowKey(songsIdx), sg, songsIdx == snap.QueuePos, th, snap)
					return layout.Dimensions{Size: image.Pt(innerW, rowH)}
				})
			}
		},
	)
}

func (u *UI) queueRow(rg layout.Context, key string, song subsonic.Song, current bool, th uiTheme, snap appcore.Snapshot) {
	W := rg.Constraints.Max.X
	H := rg.Constraints.Max.Y
	nestedArtist := false
	_, c := u.clickable(rg, key, func(g layout.Context) layout.Dimensions {
		thumb := gtxDp(g, 46)
		withRect(g, image.Rect(4, (H-thumb)/2, 4+thumb, (H+thumb)/2), func(gg layout.Context) layout.Dimensions {
			title := song.Title
			if title == "" {
				title = i18n.T("Unknown title")
			}
			u.drawCover(gg, title, song.ID, appcore.CoverIDForSong(song), thumb, gtxDp(g, 6))
			return layout.Dimensions{Size: image.Pt(thumb, thumb)}
		})
		title := song.Title
		if title == "" {
			title = i18n.T("Unknown title")
		}
		tx := 4 + thumb + gtxDp(g, 11)
		durW := gtxDp(g, 44)
		titleColor := colText
		if current {
			titleColor = th.accent
		}
		u.drawTextRow(g, image.Rect(tx, H/2-19, W-durW-6, H/2-1), title, textOptions{size: 15, color: titleColor})
		artistRect := image.Rect(tx, H/2+1, W-durW-6, H/2+19)
		if u.drawArtistLine(g, "queue:"+key, u.songArtistRefs(song, snap), artistRect, 13, colTextDim, th.accent) {
			nestedArtist = true
		}
		u.drawTextRow(g, image.Rect(W-durW, 0, W-4, H), formatDuration(song.Duration), textOptions{size: 13, color: colTextDim, align: text.End})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}, func(g layout.Context, sz image.Point, c *clickArea) {
		fillHoverRRect(g, image.Rectangle{Max: sz}, 8, hoverA(0x12), c.hoverT())
	})
	if c.rightClicked {
		u.openTrackMenu(song)
	}
	if c.clicked && !nestedArtist {
		u.core.QueuePlayAt(queueIndexByKey(key))
	}
}

func queueRowKey(idx int) string {
	return fmt.Sprintf("queue:row:%d", idx)
}

func queueIndexByKey(key string) int {
	var idx int
	n, err := fmt.Sscanf(key, "queue:row:%d", &idx)
	if err != nil || n != 1 || idx < 0 {
		return -1
	}
	return idx
}

// --- Lyrics view ---

func (u *UI) lyricDisplayText(doc appcore.LyricsDocument, line appcore.LyricLine) string {
	if doc.Instrumental && line.Text == "Instrumental" {
		return i18n.T("Instrumental")
	}
	return line.Text
}

func (u *UI) measureTextHeight(gtx layout.Context, txt string, size int, width int, bold bool) int {
	if strings.TrimSpace(txt) == "" {
		return gtx.Sp(unit.Sp(size))
	}
	d := u.measureTextExtent(gtx, txt, width, textOptions{size: unit.Sp(size), color: colText, bold: bold, wrapWords: true})
	if d.Y < gtx.Sp(unit.Sp(size)) {
		return gtx.Sp(unit.Sp(size))
	}
	return d.Y
}

// lyricLayout stores measured line heights together with prefix offsets
// (including line spacing) so visible-range search and centering are O(log n)
// instead of re-summing every line on each frame.
type lyricLayout struct {
	heights []int
	offsets []int // offsets[i] = sum_{j<i}(heights[j]+spacing); len = len(heights)+1
}

func (u *UI) measureLyricLayout(gtx layout.Context, doc appcore.LyricsDocument, innerW, activeSize, spacing int, metricsKey string) lyricLayout {
	if cached, ok := u.lyricMetrics[metricsKey]; ok && len(cached.heights) == len(doc.Lines) {
		return cached
	}
	heights := make([]int, len(doc.Lines))
	offsets := make([]int, len(doc.Lines)+1)
	for i, line := range doc.Lines {
		txt := u.lyricDisplayText(doc, line)
		heights[i] = u.measureTextHeight(gtx, txt, activeSize, innerW, true)
		offsets[i+1] = offsets[i] + heights[i] + spacing
	}
	result := lyricLayout{heights: heights, offsets: offsets}
	if u.lyricMetrics == nil {
		u.lyricMetrics = map[string]lyricLayout{}
	}
	if len(u.lyricMetrics) >= 64 {
		for k := range u.lyricMetrics {
			delete(u.lyricMetrics, k)
			break
		}
	}
	u.lyricMetrics[metricsKey] = result
	return result
}

func lyricContentHeight(heights []int, spacing, topSpacer, bottomSpacer int) int {
	total := topSpacer + bottomSpacer + len(heights)*spacing
	for _, h := range heights {
		total += h
	}
	return total
}

// lyricVisibleRangeLayout is the prefix-sum backed counterpart of
// lyricVisibleRange used by the live lyrics views.
func lyricVisibleRangeLayout(lyr lyricLayout, topSpacer, off, viewportH, buffer int) (start, end, startY int) {
	heights := lyr.heights
	n := len(heights)
	if n == 0 || len(lyr.offsets) <= n {
		return 0, 0, topSpacer
	}
	if off < 0 {
		off = 0
	}
	first := sort.Search(n, func(i int) bool {
		return topSpacer+lyr.offsets[i]+heights[i] >= off
	})
	if first >= n {
		return n, n, topSpacer + lyr.offsets[n]
	}
	bottomLimit := off + viewportH
	lastExclusive := sort.Search(n, func(i int) bool {
		return topSpacer+lyr.offsets[i] >= bottomLimit
	})
	if lastExclusive < first {
		lastExclusive = first
	}
	start = first - buffer
	if start < 0 {
		start = 0
	}
	end = lastExclusive + buffer
	if end > n {
		end = n
	}
	startY = topSpacer + lyr.offsets[start]
	return start, end, startY
}

// lyricVisibleRange returns the half-open range [start,end) of lyric lines to
// render for the viewport at off, padded by buffer lines above and below, and
// the absolute y position of the first rendered line.
func lyricVisibleRange(heights []int, spacing, topSpacer, off, viewportH, buffer int) (start, end, startY int) {
	if len(heights) == 0 {
		return 0, 0, topSpacer
	}
	if off < 0 {
		off = 0
	}
	y := topSpacer
	first := 0
	for first < len(heights) && y+heights[first] < off {
		y += heights[first] + spacing
		first++
	}
	if first >= len(heights) {
		return len(heights), len(heights), y
	}
	lastExclusive := first
	yy := y
	bottomLimit := off + viewportH
	for lastExclusive < len(heights) && yy < bottomLimit {
		yy += heights[lastExclusive] + spacing
		lastExclusive++
	}
	start = first - buffer
	if start < 0 {
		start = 0
	}
	end = lastExclusive + buffer
	if end > len(heights) {
		end = len(heights)
	}
	startY = topSpacer
	for i := 0; i < start; i++ {
		startY += heights[i] + spacing
	}
	return start, end, startY
}

func lyricOpacityAt(target, idx int) float32 {
	d := target - idx
	if d < 0 {
		d = -d
	}
	switch d {
	case 0:
		return 1
	case 1:
		return 0.28
	case 2:
		return 0.16
	default:
		return 0
	}
}

func lyricScaleAt(target, idx int) float32 {
	if target == idx {
		return 1
	}
	return 0.66
}

// drawLyricLineScaled lays out the line at its base font size and width, then
// scales the whole text block around its left edge and vertical center. This
// keeps line breaks fixed while the active line grows/shrinks, instead of
// reflowing words as the font size changes.
func (u *UI) drawLyricLineScaled(gtx layout.Context, txt string, size float32, col color.NRGBA, scale float32, lw, lh int) layout.Dimensions {
	if scale <= 0.001 {
		return layout.Dimensions{Size: image.Pt(lw, lh)}
	}
	if scale != 1 {
		origin := f32.Pt(0, float32(lh)/2)
		tr := op.Affine(f32.Affine2D{}.Scale(origin, f32.Pt(scale, scale))).Push(gtx.Ops)
		defer tr.Pop()
	}
	u.drawTextRect(gtx, image.Rect(0, 0, lw, lh), txt, textOptions{
		size: unit.Sp(size), color: col, bold: true, wrapWords: true,
	})
	return layout.Dimensions{Size: image.Pt(lw, lh)}
}

func (u *UI) lyricsView(gtx layout.Context, snap appcore.Snapshot, th uiTheme, key string, W, H int, compact bool) layout.Dimensions {
	doc := snap.Lyrics.Doc
	msg := snap.Lyrics.Message
	if len(doc.Lines) == 0 {
		if msg == "" {
			msg = "Play a track to load lyrics."
		}
		inner := gtx
		msgH := gtx.Sp(15) * 4
		if msgH > H-8 {
			msgH = maxInt(20, H-8)
		}
		inner.Constraints = layout.Constraints{Min: image.Pt(W, msgH), Max: image.Pt(W, msgH)}
		y := (H - msgH) / 2
		if y < 0 {
			y = 0
		}
		tr := op.Offset(image.Pt(0, y)).Push(gtx.Ops)
		u.drawText(inner, i18n.T(msg), textOptions{size: 15, color: textAlphaA(0x8C), align: text.Middle, wrapWords: true})
		tr.Pop()
		return layout.Dimensions{Size: image.Pt(W, H)}
	}

	padX := 24
	activeSize := 26
	spacingDP := float32(18)
	if !compact {
		padX = 60
		activeSize = int(float64(H) * 0.085)
		if activeSize < 46 {
			activeSize = 46
		}
		if activeSize > 86 {
			activeSize = 86
		}
		spacingDP = 30
	} else if H < 420 {
		activeSize = 22
		spacingDP = 14
	}
	padPx := gtx.Dp(unit.Dp(float32(padX)))
	innerW := W - 2*padPx
	if innerW < 60 {
		innerW = 60
	}
	spacing := gtx.Dp(unit.Dp(spacingDP))
	topSpacer := int(float64(H) * 0.38)
	if compact {
		topSpacer = int(float64(H) * 0.30)
	}
	bottomSpacer := int(float64(H) * 0.55)
	if compact {
		bottomSpacer = int(float64(H) * 0.35)
	}
	sig := fmt.Sprintf("%s|%s|%d|%s", doc.Title, doc.Artist, len(doc.Lines), snap.Lyrics.TrackKey)
	metricsKey := fmt.Sprintf("%s|%d|%d|%d|%s", key, innerW, activeSize, spacing, sig)
	lyrLayout := u.measureLyricLayout(gtx, doc, innerW, activeSize, spacing, metricsKey)
	heights := lyrLayout.heights

	active := snap.LyricsActiveIndex
	if active < 0 {
		active = 0
	}
	if active >= len(doc.Lines) {
		active = len(doc.Lines) - 1
	}
	timed := doc.Timed
	if !timed {
		active = -1
	}
	browsing := false
	if timed {
		if ts, ok := u.lyricManual[key]; ok {
			if gtx.Now.Sub(ts) < 2*time.Second {
				browsing = true
			} else {
				delete(u.lyricManual, key)
			}
		}
	}
	syncState := u.lyricSync[key]
	prevBrowsing := syncState.browsing
	changed := syncState.sig != sig || syncState.width != innerW || syncState.active != active
	if changed {
		if syncState.sig != sig || syncState.width != innerW {
			u.lyricPrevActive = active
			if u.lyricPrevActive < 0 {
				u.lyricPrevActive = 0
			}
			u.lyricAnimStart = gtx.Now
		} else {
			prev := syncState.active
			if prev < 0 {
				prev = 0
			}
			u.lyricPrevActive = prev
			u.lyricAnimStart = gtx.Now
		}
		syncState.active = active
		syncState.sig = sig
		syncState.width = innerW
	}
	if syncState.browsing != browsing {
		syncState.browsing = browsing
	}
	u.lyricSync[key] = syncState
	// Re-centre on the sung line when the view changes or manual browsing ends,
	// but never fight the user while they are scrolling the sheet by hand.
	if timed && active >= 0 && (!browsing && (changed || prevBrowsing)) {
		center := topSpacer + lyrLayout.offsets[active] + heights[active]/2
		u.scrollRequests[key] = float32(center - H/2)
	}
	animElapsed := gtx.Now.Sub(u.lyricAnimStart).Seconds()
	if animElapsed < 0.42 {
		u.needsAnimation = true
	}
	animT := clampF(float32(animElapsed/0.42), 0, 1)
	animT = animT * animT * (3 - 2*animT)
	prevActive := u.lyricPrevActive
	if prevActive < 0 || prevActive >= len(doc.Lines) {
		prevActive = maxInt(0, active)
	}

	contentH := topSpacer + lyrLayout.offsets[len(heights)] + bottomSpacer
	return u.virtualScrollArea(gtx, key,
		func(contentW, viewportH int) int { return contentH },
		func(g layout.Context, off, contentW, viewportH int) {
			innerW := contentW - 2*padPx
			if innerW < 60 {
				innerW = 60
			}
			start, end, y := lyricVisibleRangeLayout(lyrLayout, topSpacer, off, viewportH, virtualListBufferRows)
			for li := start; li < end; li++ {
				ln := doc.Lines[li]
				lh := heights[li]
				lineText := u.lyricDisplayText(doc, ln)
				if timed {
					targetOp := lyricOpacityAt(active, li)
					prevOp := lyricOpacityAt(prevActive, li)
					op := prevOp + (targetOp-prevOp)*animT
					targetScale := lyricScaleAt(active, li)
					prevScale := lyricScaleAt(prevActive, li)
					scale := prevScale + (targetScale-prevScale)*animT
					if browsing {
						// While the reader scrolls a synced sheet by hand, show every
						// line plainly instead of hiding distant ones.
						op = 0.80
						if li == active {
							scale = 1
						} else {
							scale = 0.66
						}
					}
					if op > 0.01 && strings.TrimSpace(lineText) != "" {
						alpha := uint8(clamp01(float64(op)) * 255)
						textColor := textAlphaA(alpha)
						r := image.Rect(padPx, y, padPx+innerW, y+lh)
						withRect(g, r, func(lg layout.Context) layout.Dimensions {
							lw, lhh := innerW, lh
							drawLine := func(dg layout.Context) layout.Dimensions {
								return u.drawLyricLineScaled(dg, lineText, float32(activeSize), textColor, scale, lw, lhh)
							}
							_, lc := u.clickable(lg, fmt.Sprintf("lyric:%s:%d", key, li), drawLine, nil)
							if lc.clicked {
								u.core.SeekSeconds(ln.Time + 0.01)
							}
							return layout.Dimensions{Size: image.Pt(lw, lhh)}
						})
					}
				} else if strings.TrimSpace(lineText) != "" {
					r := image.Rect(padPx, y, padPx+innerW, y+lh)
					withRect(g, r, func(lg layout.Context) layout.Dimensions {
						lw, lhh := innerW, lh
						u.drawTextRect(lg, image.Rect(0, 0, lw, lhh), lineText, textOptions{
							size: unit.Sp(activeSize), color: textAlphaA(0xCC), bold: true, wrapWords: true,
						})
						return layout.Dimensions{Size: image.Pt(lw, lhh)}
					})
				}
				y += lh + spacing
			}
		},
	)
}
