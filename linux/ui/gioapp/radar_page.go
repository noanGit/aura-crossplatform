package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/layout"
	"gioui.org/unit"
)

func (u *UI) syncRadarSelection(snap appcore.Snapshot) {
	if snap.Route.Name != "radar" || !snap.Cfg.RadarEnabled {
		u.radarReleaseID = ""
		return
	}
	if u.radarReleaseID == "" {
		return
	}
	found := false
	for _, release := range snap.Radar.Releases {
		if release.ID == u.radarReleaseID {
			found = true
			break
		}
	}
	if !found {
		u.radarReleaseID = ""
		return
	}
	if u.core == nil || snap.Radar.Loading {
		return
	}
	_, hasTracks := snap.Radar.TrackLists[u.radarReleaseID]
	loading := snap.Radar.TrackLoading[u.radarReleaseID]
	errText := snap.Radar.TrackErrors[u.radarReleaseID]
	if !hasTracks && !loading && errText == "" {
		u.core.LoadRadarTracks(u.radarReleaseID, false)
	}
}

func (u *UI) selectedRadarRelease(snap appcore.Snapshot) (appcore.RadarRelease, bool) {
	if u.radarReleaseID == "" {
		return appcore.RadarRelease{}, false
	}
	for _, release := range snap.Radar.Releases {
		if release.ID == u.radarReleaseID {
			return release, true
		}
	}
	return appcore.RadarRelease{}, false
}

func radarTypeLabel(release appcore.RadarRelease) string {
	return i18n.T(release.TypeKey())
}

func radarDateLabel(released string, withYear bool) string {
	t, err := time.Parse("2006-01-02", strings.TrimSpace(released))
	if err != nil {
		return strings.TrimSpace(released)
	}
	month := wrappedMonthName(int(t.Month()))
	if month == "" {
		month = t.Format("Jan")
	}
	if withYear {
		return fmt.Sprintf("%d %s %d", t.Day(), month, t.Year())
	}
	return fmt.Sprintf("%d %s", t.Day(), month)
}

func radarCoverID(release appcore.RadarRelease) string {
	if release.HasCover() {
		return release.LargeCover()
	}
	return ""
}

func radarReleaseDetails(release appcore.RadarRelease, lacking int, hasLacking bool) string {
	parts := []string{
		release.Byline(),
		radarTypeLabel(release),
		radarDateLabel(release.Released, false),
	}
	if hasLacking && lacking > 0 {
		parts = append(parts, i18n.NToGet(lacking))
	}
	return strings.Join(parts, " · ")
}

func radarReleaseMeta(release appcore.RadarRelease, lacking int, hasLacking bool, tracks []appcore.RadarTrack) string {
	parts := []string{
		radarTypeLabel(release),
		radarDateLabel(release.Released, true),
	}
	if len(tracks) > 0 {
		parts = append(parts, i18n.NSongs(len(tracks)))
		seconds := 0
		for _, track := range tracks {
			if track.Duration > 0 {
				seconds += track.Duration
			}
		}
		if seconds > 0 {
			mins := seconds / 60
			if mins < 1 {
				mins = 1
			}
			parts = append(parts, i18n.Tf("%d min", mins))
		}
	}
	if hasLacking && lacking > 0 {
		parts = append(parts, i18n.NToGet(lacking))
	}
	return strings.Join(parts, " · ")
}

func (u *UI) radarBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	if !snap.Cfg.RadarEnabled {
		return u.radarOffBody(th)
	}
	if release, ok := u.selectedRadarRelease(snap); ok {
		return u.radarReleaseBody(snap, release, th)
	}
	return u.radarListBody(snap, th)
}

func (u *UI) radarRefreshAction(snap appcore.Snapshot, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		H := gtx.Constraints.Max.Y
		if W <= 0 {
			W = gtx.Dp(unit.Dp(128))
		}
		if H <= 0 {
			H = gtx.Dp(unit.Dp(38))
		}
		withRect(gtx, image.Rect(0, 0, W, H), func(bg layout.Context) layout.Dimensions {
			u.button(bg, "radar:refresh", buttonSpec{
				Label:    i18n.T("Refresh"),
				Icon:     "repeat",
				IconSize: 15,
				W:        W,
				H:        H,
				Disabled: snap.Radar.Loading || !snap.Cfg.RadarEnabled,
			}, th, func() {
				u.core.RefreshRadar()
			})
			return layout.Dimensions{Size: image.Pt(W, H)}
		})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) radarHeaderWidget(snap appcore.Snapshot, th uiTheme) layout.Widget {
	return u.pageHeaderWithActions(i18n.T("Radar"), i18n.T("New releases from your artists"), 128, 38, u.radarRefreshAction(snap, th))
}

func (u *UI) radarOffBody(th uiTheme) layout.Widget {
	return u.vstack(16,
		u.pageHeader(i18n.T("Radar"), i18n.T("New releases from your artists")),
		func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			if W <= 0 {
				W = gtx.Constraints.Min.X
			}
			if W <= 0 {
				W = gtx.Dp(unit.Dp(640))
			}
			gtx.Constraints.Min.X = W
			H := gtx.Dp(unit.Dp(136))
			if W < gtx.Dp(unit.Dp(520)) {
				H = gtx.Dp(unit.Dp(184))
			}
			glassPanel(gtx, image.Rect(0, 0, W, H), 16)
			pad := gtx.Dp(unit.Dp(22))
			u.drawIconTintAt(gtx, pad, gtx.Dp(unit.Dp(22)), "radar", 20, colTextDim)
			u.drawTextRow(gtx, image.Rect(pad+gtx.Dp(unit.Dp(30)), gtx.Dp(unit.Dp(16)), W-pad, gtx.Dp(unit.Dp(46))),
				i18n.T("Radar is off"), textOptions{size: 18, color: colText, bold: true})
			noteW := W - 2*pad
			if W >= gtx.Dp(unit.Dp(520)) {
				noteW = W - 2*pad - gtx.Dp(unit.Dp(160))
			}
			u.drawTextFlow(gtx, pad, gtx.Dp(unit.Dp(52)), maxInt(120, noteW),
				i18n.T("Turn it on in Settings → Release Radar to find new releases from your artists."),
				textOptions{size: 14, color: colTextDim, wrapWords: true})
			btnW := gtx.Dp(unit.Dp(154))
			btnH := gtx.Dp(unit.Dp(36))
			btnX := W - pad - btnW
			btnY := gtx.Dp(unit.Dp(84))
			if W < gtx.Dp(unit.Dp(520)) {
				btnX = pad
				btnY = H - pad - btnH
			}
			withRect(gtx, image.Rect(btnX, btnY, btnX+btnW, btnY+btnH), func(bg layout.Context) layout.Dimensions {
				u.button(bg, "radar:open-settings", buttonSpec{Label: i18n.T("Open Settings"), W: btnW, H: btnH, TextSize: 14}, th, func() {
					u.core.OpenSettings()
				})
				return layout.Dimensions{Size: image.Pt(btnW, btnH)}
			})
			return layout.Dimensions{Size: image.Pt(W, H)}
		},
	)
}

func (u *UI) radarMessageCard(title, note string, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(640))
		}
		gtx.Constraints.Min.X = W
		pad := gtx.Dp(unit.Dp(22))
		H := gtx.Dp(unit.Dp(118))
		if W < gtx.Dp(unit.Dp(480)) {
			H = gtx.Dp(unit.Dp(150))
		}
		glassPanel(gtx, image.Rect(0, 0, W, H), 16)
		u.drawTextRow(gtx, image.Rect(pad, gtx.Dp(unit.Dp(20)), W-pad, gtx.Dp(unit.Dp(48))),
			title, textOptions{size: 17, color: colText, bold: true})
		u.drawTextFlow(gtx, pad, gtx.Dp(unit.Dp(56)), maxInt(120, W-2*pad), note,
			textOptions{size: 14, color: colTextDim, wrapWords: true})
		_ = th
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) radarListActionsWidget(snap appcore.Snapshot, th uiTheme) layout.Widget {
	return u.vstack(10,
		u.textWidget(i18n.NReleases(len(snap.Radar.Releases)), textOptions{size: 14, color: colTextDim}),
		func(gtx layout.Context) layout.Dimensions {
			H := gtx.Dp(unit.Dp(38))
			specs := []buttonSpec{
				{Label: i18n.T("Play"), Icon: "play", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(104)), Accent: true},
				{Label: i18n.T("Shuffle"), Icon: "shuffle", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(136))},
			}
			fns := []func(){
				func() { u.core.PlayRadar(false) },
				func() { u.core.PlayRadar(true) },
			}
			d := u.drawActionButtonsFlow(gtx, "radar:list-actions", specs, th, fns)
			return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, d.Size.Y)}
		},
	)
}

// drawRadarTrailCheck draws the in-library checkmark centered in a row's
// trailing action slot, matching the alignment of the play icon. Using a
// vector glyph avoids the baseline/advance offsets of the "✓" text rune,
// which sat lower and further right than the surrounding rows' icons.
func drawRadarTrailCheck(g layout.Context, trail image.Rectangle, c color.NRGBA) {
	size := gtxDp(g, 22)
	if size > trail.Dx() {
		size = trail.Dx()
	}
	if size > trail.Dy() {
		size = trail.Dy()
	}
	if size <= 0 {
		return
	}
	x := trail.Min.X + (trail.Dx()-size)/2
	y := trail.Min.Y + (trail.Dy()-size)/2
	drawSettingsCheck(g, image.Rect(x, y, x+size, y+size), c)
}

func (u *UI) radarReleaseListWidget(snap appcore.Snapshot, th uiTheme) layout.Widget {
	releases := snap.Radar.Releases
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(640))
		}
		gtx.Constraints.Min.X = W
		if len(releases) == 0 {
			return layout.Dimensions{Size: image.Pt(W, 0)}
		}
		rowH := gtx.Dp(unit.Dp(66))
		pad := gtx.Dp(unit.Dp(6))
		H := pad*2 + len(releases)*rowH
		glassPanel(gtx, image.Rect(0, 0, W, H), 16)
		innerW := W - 2*pad
		withRect(gtx, image.Rect(pad, pad, W-pad, H-pad), func(lg layout.Context) layout.Dimensions {
			startIdx, endIdx := u.cullItems(len(releases), 0, rowH, virtualListBufferRows)
			for i := startIdx; i < endIdx; i++ {
				idx := i
				release := releases[i]
				y := i * rowH
				withRect(lg, image.Rect(0, y, innerW, y+rowH), func(rg layout.Context) layout.Dimensions {
					key := fmt.Sprintf("radar:release:%s", release.ID)
					_, c := u.clickable(rg, key, func(dg layout.Context) layout.Dimensions {
						hover := u.clickState(key).hoverT()
						coverSize := gtxDp(dg, 50)
						coverX := gtxDp(dg, 8)
						coverY := (rowH - coverSize) / 2
						withRect(dg, image.Rect(coverX, coverY, coverX+coverSize, coverY+coverSize), func(cg layout.Context) layout.Dimensions {
							u.drawCoverState(cg, release.Title, release.ID, radarCoverID(release), coverSize, gtxDp(cg, 6), hover)
							return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
						})
						trailingW := gtxDp(dg, 34)
						textX := coverX + coverSize + gtxDp(dg, 12)
						textRight := maxInt(textX+40, innerW-gtxDp(dg, 12)-trailingW)
						hasLibrary := len(snap.Radar.InLibrary[release.ID]) > 0
						lackingCount, partial := snap.Radar.Lacking[release.ID]
						held := hasLibrary && !partial
						title := strings.TrimSpace(release.Title)
						if title == "" {
							title = i18n.T("Unknown album")
						}
						titleColor := colText
						if hover > 0.001 {
							titleColor = hoverMix(colText, th.accent, 0.25*hover)
						}
						u.drawTextRow(dg, image.Rect(textX, rowH/2-gtxDp(dg, 23), textRight, rowH/2-gtxDp(dg, 2)),
							title, textOptions{size: 15, color: titleColor, bold: true})
						details := radarReleaseDetails(release, lackingCount, partial)
						u.drawTextRow(dg, image.Rect(textX, rowH/2+gtxDp(dg, 1), textRight, rowH/2+gtxDp(dg, 22)),
							details, textOptions{size: 13, color: colTextDim})
						trailX := innerW - trailingW - gtxDp(dg, 4)
						trailRect := image.Rect(trailX, 0, trailX+trailingW, rowH)
						if held {
							drawRadarTrailCheck(dg, trailRect, th.accent)
						} else {
							u.drawIconTintCentered(dg, trailRect, "play", 15, colTextDim)
						}
						if idx < len(releases)-1 {
							fillRect(dg, image.Rect(gtxDp(dg, 10), rowH-1, innerW-gtxDp(dg, 10), rowH), whiteA(0x08))
						}
						return layout.Dimensions{Size: image.Pt(innerW, rowH)}
					}, func(dg layout.Context, sz image.Point, c *clickArea) {
						fillHoverRRect(dg, image.Rectangle{Max: sz}, 10, hoverA(0x0C), c.hoverT())
					})
					if c.clicked {
						u.radarReleaseID = release.ID
						u.core.LoadRadarTracks(release.ID, false)
					}
					return layout.Dimensions{Size: image.Pt(innerW, rowH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(innerW, len(releases)*rowH)}
		})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) radarListBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	header := u.radarHeaderWidget(snap, th)
	r := snap.Radar
	children := []layout.Widget{header}
	switch {
	case len(r.Releases) == 0 && r.Error != "":
		children = append(children, u.errorBanner(r.Error, th, func() { u.core.RefreshRadar() }))
		return u.vstack(16, children...)
	case len(r.Releases) == 0 && (r.Loading || !r.Loaded):
		children = append(children, u.radarMessageCard(i18n.T("Loading new releases..."), i18n.T("New releases from your artists"), th))
		return u.vstack(16, children...)
	case len(r.Releases) == 0:
		children = append(children, u.radarMessageCard(
			i18n.T("No new releases from your artists this month."),
			i18n.T("Check back later, or refresh to look again."), th))
		return u.vstack(16, children...)
	}
	if r.Error != "" {
		children = append(children, u.errorBanner(r.Error, th, func() { u.core.RefreshRadar() }))
	}
	children = append(children,
		u.radarListActionsWidget(snap, th),
		u.radarReleaseListWidget(snap, th),
	)
	return u.vstack(16, children...)
}

func (u *UI) radarBackWidget(th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(640))
		}
		gtx.Constraints.Min.X = W
		btnW := gtx.Dp(unit.Dp(96))
		btnH := gtx.Dp(unit.Dp(34))
		withRect(gtx, image.Rect(0, 0, btnW, btnH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, "radar:detail:back", buttonSpec{Label: i18n.T("Back"), Icon: "chevron-left", IconSize: 15, W: btnW, H: btnH, Flat: true, TextSize: 14}, th, func() {
				u.radarReleaseID = ""
			})
			return layout.Dimensions{Size: image.Pt(btnW, btnH)}
		})
		return layout.Dimensions{Size: image.Pt(W, btnH)}
	}
}

func (u *UI) radarBylineWidget(release appcore.RadarRelease, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(640))
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(26))
		textLine := release.Byline()
		if strings.TrimSpace(release.Artist.ID) == "" {
			u.drawTextRow(gtx, image.Rect(0, 0, W, H), textLine, textOptions{size: 16, color: colTextDim})
			return layout.Dimensions{Size: image.Pt(W, H)}
		}
		key := "radar:detail:artist"
		_, c := u.clickable(gtx, key, func(g layout.Context) layout.Dimensions {
			col := hoverMix(colTextDim, th.accent, u.clickState(key).hoverT())
			u.drawTextRow(g, image.Rect(0, 0, W, H), textLine, textOptions{size: 16, color: col, bold: true})
			return layout.Dimensions{Size: image.Pt(W, H)}
		}, nil)
		if c.clicked {
			u.core.OpenArtist(subsonic.Artist{ID: release.Artist.ID, Name: release.Artist.Name})
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) radarDetailActionsWidget(snap appcore.Snapshot, release appcore.RadarRelease, th uiTheme) layout.Widget {
	tracks := snap.Radar.TrackLists[release.ID]
	onServer := snap.Radar.InLibrary[release.ID]
	playable := len(appcore.RadarReleaseSongs(release, tracks, onServer)) > 0
	return func(gtx layout.Context) layout.Dimensions {
		H := gtx.Dp(unit.Dp(38))
		specs := []buttonSpec{
			{Label: i18n.T("Play"), Icon: "play", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(96)), Accent: true, Disabled: !playable},
			{Label: i18n.T("Shuffle"), Icon: "shuffle", IconSize: 15, H: H, W: gtx.Dp(unit.Dp(126)), Disabled: !playable},
		}
		fns := []func(){
			func() { u.core.PlayRadarRelease(release.ID, "", false) },
			func() { u.core.PlayRadarRelease(release.ID, "", true) },
		}
		if strings.TrimSpace(release.Link) != "" {
			specs = append(specs, buttonSpec{Label: i18n.T("Open in Deezer"), W: gtx.Dp(unit.Dp(172)), H: H, TextSize: 13})
			fns = append(fns, func() { _ = u.core.OpenURL(release.Link) })
		}
		specs = append(specs,
			buttonSpec{Label: i18n.T("Hide"), W: gtx.Dp(unit.Dp(88)), H: H, Flat: true, TextSize: 13},
			buttonSpec{Label: i18n.T("Stop Following"), W: gtx.Dp(unit.Dp(148)), H: H, Flat: true, TextSize: 13},
		)
		fns = append(fns,
			func() {
				u.core.HideRadarRelease(release.ID)
				u.radarReleaseID = ""
			},
			func() {
				u.core.UnfollowRadarArtist(release.Artist)
				u.radarReleaseID = ""
			},
		)
		d := u.drawActionButtonsFlow(gtx, "radar:detail-actions", specs, th, fns)
		return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, d.Size.Y)}
	}
}

func (u *UI) radarTrackListWidget(snap appcore.Snapshot, release appcore.RadarRelease, tracks []appcore.RadarTrack, th uiTheme) layout.Widget {
	onServer := snap.Radar.InLibrary[release.ID]
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		if W <= 0 {
			W = gtx.Dp(unit.Dp(640))
		}
		gtx.Constraints.Min.X = W
		rowH := gtx.Dp(unit.Dp(48))
		pad := gtx.Dp(unit.Dp(6))
		H := pad*2 + len(tracks)*rowH
		glassPanel(gtx, image.Rect(0, 0, W, H), 16)
		innerW := W - 2*pad
		withRect(gtx, image.Rect(pad, pad, W-pad, H-pad), func(lg layout.Context) layout.Dimensions {
			startIdx, endIdx := u.cullItems(len(tracks), 0, rowH, virtualListBufferRows)
			for i := startIdx; i < endIdx; i++ {
				idx := i
				tr := tracks[i]
				y := i * rowH
				withRect(lg, image.Rect(0, y, innerW, y+rowH), func(rg layout.Context) layout.Dimensions {
					song, inLibrary, ok := appcore.RadarTrackSong(release, tr, onServer)
					key := fmt.Sprintf("radar:track:%s:%d", release.ID, tr.ID)
					_, c := u.clickable(rg, key, func(dg layout.Context) layout.Dimensions {
						num := tr.TrackPosition
						if num <= 0 {
							num = idx + 1
						}
						numW := gtxDp(dg, 34)
						trailW := gtxDp(dg, 34)
						u.drawTextRow(dg, image.Rect(gtxDp(dg, 8), 0, numW, rowH), fmt.Sprintf("%d", num), textOptions{size: 13, color: colTextDim})
						titleColor := colText
						if !ok && !inLibrary {
							titleColor = colFaint
						}
						title := strings.TrimSpace(tr.Title)
						if title == "" {
							title = i18n.T("Unknown title")
						}
						textRight := innerW - trailW - gtxDp(dg, 6)
						u.drawTextRow(dg, image.Rect(numW, rowH/2-gtxDp(dg, 19), textRight, rowH/2-gtxDp(dg, 1)),
							title, textOptions{size: 14, color: titleColor, bold: inLibrary})
						subtitle := ""
						if tr.Duration > 0 {
							subtitle = formatDuration(tr.Duration)
						}
						if !release.IsBy(tr.Artist) && strings.TrimSpace(tr.Artist) != "" {
							if subtitle != "" {
								subtitle = tr.Artist + " · " + subtitle
							} else {
								subtitle = tr.Artist
							}
						}
						if subtitle != "" {
							u.drawTextRow(dg, image.Rect(numW, rowH/2+gtxDp(dg, 1), textRight, rowH/2+gtxDp(dg, 20)),
								subtitle, textOptions{size: 12, color: colTextDim})
						}
						trailX := innerW - trailW - gtxDp(dg, 2)
						trailRect := image.Rect(trailX, 0, trailX+trailW, rowH)
						if inLibrary {
							drawRadarTrailCheck(dg, trailRect, th.accent)
						} else if ok {
							u.drawIconTintCentered(dg, trailRect, "play", 13, colTextDim)
						}
						if idx < len(tracks)-1 {
							fillRect(dg, image.Rect(gtxDp(dg, 8), rowH-1, innerW-gtxDp(dg, 8), rowH), whiteA(0x08))
						}
						return layout.Dimensions{Size: image.Pt(innerW, rowH)}
					}, func(dg layout.Context, sz image.Point, c *clickArea) {
						fillHoverRRect(dg, image.Rectangle{Max: sz}, 8, hoverA(0x0C), c.hoverT())
					})
					if c.clicked {
						if !ok {
							u.core.SetNote("No preview for this song.")
						} else {
							u.core.PlayRadarRelease(release.ID, song.ID, false)
						}
					}
					return layout.Dimensions{Size: image.Pt(innerW, rowH)}
				})
			}
			return layout.Dimensions{Size: image.Pt(innerW, len(tracks)*rowH)}
		})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) radarReleaseBody(snap appcore.Snapshot, release appcore.RadarRelease, th uiTheme) layout.Widget {
	tracks := snap.Radar.TrackLists[release.ID]
	loading := snap.Radar.TrackLoading[release.ID]
	errText := snap.Radar.TrackErrors[release.ID]
	lackingCount, hasLacking := snap.Radar.Lacking[release.ID]
	onServer := snap.Radar.InLibrary[release.ID]
	shownTracks := tracks
	// Show a held library copy even if Deezer was unreachable.
	if len(shownTracks) == 0 && len(onServer) > 0 && errText != "" {
		shownTracks = make([]appcore.RadarTrack, 0, len(onServer))
		for _, song := range onServer {
			shownTracks = append(shownTracks, appcore.RadarTrack{Title: song.Title, Duration: song.Duration, TrackPosition: song.Track})
		}
	}
	meta := radarReleaseMeta(release, lackingCount, hasLacking, shownTracks)
	children := []layout.Widget{
		u.radarBackWidget(th),
		u.vspace(6),
		u.detailCoverWidget(release.Title, release.ID, radarCoverID(release), 268),
		u.vspace(14),
		u.detailTitleWidget(release.Title),
		u.vspace(2),
		u.radarBylineWidget(release, th),
		u.vspace(2),
		u.wrappedTextWidget(meta, textOptions{size: 15, color: colTextDim, wrapWords: true}, 900),
		u.vspace(8),
		u.radarDetailActionsWidget(snap, release, th),
		u.vspace(14),
	}
	if len(tracks) > 0 {
		children = append(children, u.radarTrackListWidget(snap, release, tracks, th))
	} else if loading {
		children = append(children, u.radarMessageCard(i18n.T("Loading tracks..."), release.Byline(), th))
	} else if errText != "" {
		children = append(children, u.errorBanner(errText, th, func() { u.core.LoadRadarTracks(release.ID, true) }))
		if len(onServer) > 0 {
			children = append(children, u.vspace(2), u.textWidget(i18n.T("In your library"), textOptions{size: 15, color: colTextDim}),
				u.songTableWidget("radar:held:"+release.ID, onServer, true, th, snap, func(i int) {
					if i >= 0 && i < len(onServer) {
						u.core.PlayRadarRelease(release.ID, onServer[i].ID, false)
					}
				}))
		}
	} else {
		children = append(children, u.radarMessageCard(i18n.T("Loading tracks..."), release.Byline(), th))
	}
	return u.vstack(0, children...)
}
