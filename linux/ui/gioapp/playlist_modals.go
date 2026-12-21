package gioapp

import (
	"fmt"
	"image"
	"strings"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/layout"
	"gioui.org/text"
	"gioui.org/unit"
)

// --- Playlist modal state ---

func (u *UI) closePlaylistModals() {
	u.playlistCreateOpen = false
	u.playlistCreateSong = ""
	u.playlistRenameOpen = false
	u.playlistDeleteOpen = false
	u.playlistAddOpen = false
	u.playlistAddSong = subsonic.Song{}
	u.playlistModalID = ""
	u.playlistModalName = ""
}

// closeTopModal closes the topmost modal overlay and reports whether one was open.
func (u *UI) closeTopModal() bool {
	if u.update.modalOpen && !u.update.downloading {
		u.update.modalOpen = false
		u.update.errMsg = ""
		return true
	}
	switch {
	case u.shareOpen:
		u.closeShareModal()
		return true
	case u.trackInfoOpen:
		u.closeTrackInfoModal()
		return true
	case u.playlistCreateOpen:
		u.playlistCreateOpen = false
		u.playlistCreateSong = ""
		return true
	case u.playlistRenameOpen:
		u.playlistRenameOpen = false
		u.playlistModalID = ""
		u.playlistModalName = ""
		return true
	case u.playlistDeleteOpen:
		u.playlistDeleteOpen = false
		u.playlistModalID = ""
		u.playlistModalName = ""
		return true
	case u.playlistAddOpen:
		u.playlistAddOpen = false
		u.playlistAddSong = subsonic.Song{}
		return true
	}
	return false
}

func (u *UI) openCreatePlaylistModal(forSongID string) {
	u.closePlaylistModals()
	u.playlistCreateSong = forSongID
	u.setEditorText("playlist:create:name", "")
	u.requestFocus("playlist:create:name")
	u.playlistCreateOpen = true
}

func (u *UI) openRenamePlaylistModal(id, name string) {
	u.closePlaylistModals()
	u.playlistModalID = id
	u.playlistModalName = name
	u.setEditorText("playlist:rename:name", name)
	u.requestFocus("playlist:rename:name")
	u.playlistRenameOpen = true
}

func (u *UI) openDeletePlaylistModal(id, name string) {
	u.closePlaylistModals()
	u.playlistModalID = id
	u.playlistModalName = name
	u.playlistDeleteOpen = true
}

func (u *UI) openAddToPlaylistModal(song subsonic.Song, snap appcore.Snapshot) {
	if song.ID == "" {
		return
	}
	u.closePlaylistModals()
	u.trackMenuOpen = false
	u.albumMenuOpen = false
	u.artistMenuOpen = false
	u.playlistAddSong = song
	u.playlistAddOpen = true
	if !snap.PlaylistsLoaded && !snap.PlaylistsLoading {
		u.core.LoadPlaylists()
	}
}

func (u *UI) submitCreatePlaylist(raw string) {
	name := strings.TrimSpace(raw)
	if name == "" {
		return
	}
	songID := u.playlistCreateSong
	u.playlistCreateOpen = false
	u.playlistCreateSong = ""
	if songID != "" {
		u.core.CreatePlaylist(name, []string{songID})
	} else {
		u.core.CreatePlaylist(name, nil)
	}
}

func (u *UI) submitRenamePlaylist(raw string) {
	name := strings.TrimSpace(raw)
	if name == "" || u.playlistModalID == "" {
		return
	}
	id := u.playlistModalID
	u.playlistRenameOpen = false
	u.playlistModalID = ""
	u.playlistModalName = ""
	u.core.RenamePlaylist(id, name)
}

func (u *UI) submitDeletePlaylist() {
	id := u.playlistModalID
	u.playlistDeleteOpen = false
	u.playlistModalID = ""
	u.playlistModalName = ""
	if id != "" {
		u.core.DeletePlaylist(id)
	}
}

// --- Modal drawing helpers ---

func modalRect(W, H, pw, ph int) image.Rectangle {
	maxW := W - 32
	if maxW < 160 {
		maxW = W
	}
	if pw > maxW {
		pw = maxW
	}
	maxH := H - 32
	if maxH < 120 {
		maxH = H
	}
	if ph > maxH {
		ph = maxH
	}
	x := (W - pw) / 2
	y := (H - ph) / 2
	return image.Rect(x, y, x+pw, y+ph)
}

func (u *UI) modalPanel(gtx layout.Context, key string, rect image.Rectangle, content func(layout.Context)) layout.Dimensions {
	return withRect(gtx, rect, func(g layout.Context) layout.Dimensions {
		d, _ := u.clickable(g, key, func(pg layout.Context) layout.Dimensions {
			size := rect.Size()
			glassPanel(pg, image.Rectangle{Max: size}, 16)
			content(pg)
			return layout.Dimensions{Size: size}
		}, nil)
		return d
	})
}

func (u *UI) drawModals(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	switch {
	case u.shareOpen:
		u.drawShareModal(gtx, snap, th, W, H)
	case u.trackInfoOpen:
		u.drawTrackInfoModal(gtx, snap, th, W, H)
	case u.playlistCreateOpen:
		u.drawPlaylistNameModal(gtx, snap, th, W, H, "playlistmodal:create", i18n.T("New Playlist"), "playlist:create:name", i18n.T("Playlist name"), i18n.T("Create"), func() {
			u.playlistCreateOpen = false
			u.playlistCreateSong = ""
		}, u.submitCreatePlaylist)
	case u.playlistRenameOpen:
		u.drawPlaylistNameModal(gtx, snap, th, W, H, "playlistmodal:rename", i18n.T("Rename Playlist"), "playlist:rename:name", i18n.T("Playlist name"), i18n.T("Save"), func() {
			u.playlistRenameOpen = false
			u.playlistModalID = ""
			u.playlistModalName = ""
		}, u.submitRenamePlaylist)
	case u.playlistDeleteOpen:
		u.drawDeletePlaylistModal(gtx, snap, th, W, H)
	case u.playlistAddOpen:
		u.drawAddToPlaylistModal(gtx, snap, th, W, H)
	}
}

func (u *UI) drawPlaylistNameModal(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int, modalKey, title, editorKey, hint, confirmLabel string, onCancel func(), onConfirm func(string)) {
	u.drawScrim(gtx, W, H, 0.55)
	u.drawModalBackdrop(gtx, modalKey+":backdrop", W, H, onCancel)
	pw := gtx.Dp(unit.Dp(460))
	ph := gtx.Dp(unit.Dp(218))
	rect := modalRect(W, H, pw, ph)
	_ = snap
	u.modalPanel(gtx, modalKey+":panel", rect, func(pg layout.Context) {
		pw, ph := rect.Dx(), rect.Dy()
		pad := pg.Dp(unit.Dp(24))
		titleRect := image.Rect(pad, pad, pw-pad, pad+pg.Dp(unit.Dp(48)))
		u.drawTextFlow(pg, titleRect.Min.X, titleRect.Min.Y, titleRect.Dx(), title, textOptions{size: 34, color: colText, heading: true})
		fieldH := pg.Dp(unit.Dp(44))
		fieldY := pad + pg.Dp(unit.Dp(62))
		fieldW := pw - 2*pad
		withRect(pg, image.Rect(pad, fieldY, pad+fieldW, fieldY+fieldH), func(eg layout.Context) layout.Dimensions {
			u.drawEditor(eg, editorKey, hint, fieldW, fieldH, false, th, 15, nil, func(v string) {
				onConfirm(v)
			}, nil, nil)
			return layout.Dimensions{Size: image.Pt(fieldW, fieldH)}
		})
		btnH := pg.Dp(unit.Dp(36))
		by := ph - pad - btnH
		confirmW := pg.Dp(unit.Dp(116))
		cancelW := pg.Dp(unit.Dp(98))
		gap := pg.Dp(unit.Dp(10))
		confirmX := pw - pad - confirmW
		cancelX := confirmX - gap - cancelW
		disabled := strings.TrimSpace(u.editorText(editorKey)) == ""
		withRect(pg, image.Rect(cancelX, by, cancelX+cancelW, by+btnH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, modalKey+":cancel", buttonSpec{Label: i18n.T("Cancel"), W: cancelW, H: btnH, Flat: true}, th, onCancel)
			return layout.Dimensions{Size: image.Pt(cancelW, btnH)}
		})
		withRect(pg, image.Rect(confirmX, by, confirmX+confirmW, by+btnH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, modalKey+":confirm", buttonSpec{Label: confirmLabel, W: confirmW, H: btnH, Accent: true, Disabled: disabled}, th, func() {
				onConfirm(u.editorText(editorKey))
			})
			return layout.Dimensions{Size: image.Pt(confirmW, btnH)}
		})
	})
}

func (u *UI) drawDeletePlaylistModal(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	_ = snap
	name := u.playlistModalName
	if name == "" {
		name = i18n.T("Playlist")
	}
	u.drawScrim(gtx, W, H, 0.55)
	u.drawModalBackdrop(gtx, "playlistmodal:delete:backdrop", W, H, func() {
		u.playlistDeleteOpen = false
		u.playlistModalID = ""
		u.playlistModalName = ""
	})
	pw := gtx.Dp(unit.Dp(440))
	ph := gtx.Dp(unit.Dp(216))
	rect := modalRect(W, H, pw, ph)
	u.modalPanel(gtx, "playlistmodal:delete:panel", rect, func(pg layout.Context) {
		pw, ph := rect.Dx(), rect.Dy()
		pad := pg.Dp(unit.Dp(24))
		u.drawTextFlow(pg, pad, pad, pw-2*pad, i18n.T("Delete Playlist?"), textOptions{size: 32, color: colText, heading: true})
		body := i18n.Tf("Are you sure you want to delete \"%s\"? This cannot be undone.", name)
		u.drawTextRect(pg, image.Rect(pad, pad+pg.Dp(unit.Dp(52)), pw-pad, ph-pg.Dp(unit.Dp(68))), body, textOptions{size: 14, color: colTextDim, wrapWords: true, maxLines: 3})
		btnH := pg.Dp(unit.Dp(36))
		by := ph - pad - btnH
		deleteW := pg.Dp(unit.Dp(116))
		cancelW := pg.Dp(unit.Dp(98))
		gap := pg.Dp(unit.Dp(10))
		deleteX := pw - pad - deleteW
		cancelX := deleteX - gap - cancelW
		withRect(pg, image.Rect(cancelX, by, cancelX+cancelW, by+btnH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, "playlistmodal:delete:cancel", buttonSpec{Label: i18n.T("Cancel"), W: cancelW, H: btnH, Flat: true}, th, func() {
				u.playlistDeleteOpen = false
				u.playlistModalID = ""
				u.playlistModalName = ""
			})
			return layout.Dimensions{Size: image.Pt(cancelW, btnH)}
		})
		withRect(pg, image.Rect(deleteX, by, deleteX+deleteW, by+btnH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, "playlistmodal:delete:confirm", buttonSpec{Label: i18n.T("Delete"), W: deleteW, H: btnH, Accent: true}, th, u.submitDeletePlaylist)
			return layout.Dimensions{Size: image.Pt(deleteW, btnH)}
		})
	})
}

func (u *UI) drawAddToPlaylistModal(gtx layout.Context, snap appcore.Snapshot, th uiTheme, W, H int) {
	song := u.playlistAddSong
	if song.ID == "" {
		u.playlistAddOpen = false
		return
	}
	u.drawScrim(gtx, W, H, 0.55)
	u.drawModalBackdrop(gtx, "playlistmodal:add:backdrop", W, H, func() {
		u.playlistAddOpen = false
		u.playlistAddSong = subsonic.Song{}
	})
	pw := gtx.Dp(unit.Dp(460))
	if pw > W-32 {
		pw = W - 32
	}
	maxListH := H - gtx.Dp(unit.Dp(230))
	if maxListH < gtx.Dp(unit.Dp(90)) {
		maxListH = gtx.Dp(unit.Dp(90))
	}
	rowH := gtx.Dp(unit.Dp(44))
	listH := len(snap.Playlists) * rowH
	if listH < gtx.Dp(unit.Dp(56)) {
		listH = gtx.Dp(unit.Dp(56))
	}
	if listH > maxListH {
		listH = maxListH
	}
	ph := gtx.Dp(unit.Dp(96)) + listH + gtx.Dp(unit.Dp(74))
	rect := modalRect(W, H, pw, ph)
	u.modalPanel(gtx, "playlistmodal:add:panel", rect, func(pg layout.Context) {
		pw, ph := rect.Dx(), rect.Dy()
		pad := pg.Dp(unit.Dp(24))
		u.drawTextFlow(pg, pad, pad, pw-2*pad, i18n.T("Add to Playlist"), textOptions{size: 34, color: colText, heading: true})
		title := song.Title
		if title == "" {
			title = i18n.T("Unknown title")
		}
		artist := song.Artist
		if artist == "" {
			artist = i18n.T("Unknown artist")
		}
		songLabel := title + " · " + artist
		u.drawTextRow(pg, image.Rect(pad, pad+pg.Dp(unit.Dp(46)), pw-pad, pad+pg.Dp(unit.Dp(68))), songLabel, textOptions{size: 13, color: colTextDim})
		listY := gtx.Dp(unit.Dp(96))
		listW := pw - 2*pad
		withRect(pg, image.Rect(pad, listY, pad+listW, listY+listH), func(lg layout.Context) layout.Dimensions {
			u.scrollArea(lg, "playlistmodal:add:scroll", func(cg layout.Context) layout.Dimensions {
				cw := cg.Constraints.Max.X
				if cw <= 0 {
					cw = listW
				}
				if len(snap.Playlists) == 0 {
					u.drawTextRect(cg, image.Rect(8, 10, cw-8, 52), i18n.T("No playlists found."), textOptions{size: 13, color: colTextDim})
					return layout.Dimensions{Size: image.Pt(cw, 56)}
				}
				rH := cg.Dp(unit.Dp(44))
				startIdx, endIdx := u.cullItems(len(snap.Playlists), 0, rH, virtualListBufferRows)
				for i := startIdx; i < endIdx; i++ {
					pl := snap.Playlists[i]
					idx := i
					y := i * rH
					withRect(cg, image.Rect(0, y, cw, y+rH), func(rg layout.Context) layout.Dimensions {
						_, c := u.clickable(rg, fmt.Sprintf("playlistmodal:add:item:%d:%s", idx, pl.ID), func(dg layout.Context) layout.Dimensions {
							name := pl.Name
							if name == "" {
								name = i18n.T("Playlist")
							}
							u.drawTextRow(dg, image.Rect(10, 0, cw-96, rH), name, textOptions{size: 14, color: colText})
							u.drawTextRow(dg, image.Rect(cw-90, 0, cw-10, rH), i18n.NSongs(pl.SongCount), textOptions{size: 12, color: colMuted, align: text.End})
							return layout.Dimensions{Size: image.Pt(cw, rH)}
						}, func(dg layout.Context, sz image.Point, c *clickArea) {
							fillHoverRRect(dg, image.Rectangle{Max: sz}, 8, hoverA(0x0C), c.hoverT())
						})
						if c.clicked {
							songID := song.ID
							playlistID := pl.ID
							u.playlistAddOpen = false
							u.playlistAddSong = subsonic.Song{}
							u.core.AddSongToPlaylist(playlistID, songID)
						}
						return layout.Dimensions{Size: image.Pt(cw, rH)}
					})
				}
				return layout.Dimensions{Size: image.Pt(cw, len(snap.Playlists)*rH)}
			})
			return layout.Dimensions{Size: image.Pt(listW, listH)}
		})
		btnH := pg.Dp(unit.Dp(38))
		nw := pg.Dp(unit.Dp(184))
		if nw > pw-2*pad {
			nw = pw - 2*pad
		}
		by := ph - pg.Dp(unit.Dp(20)) - btnH
		if by < listY+listH+pg.Dp(unit.Dp(8)) {
			by = listY + listH + pg.Dp(unit.Dp(8))
		}
		withRect(pg, image.Rect(pad, by, pad+nw, by+btnH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, "playlistmodal:add:new", buttonSpec{Label: i18n.T("New Playlist..."), W: nw, H: btnH, TextSize: 14}, th, func() {
				songID := song.ID
				u.openCreatePlaylistModal(songID)
			})
			return layout.Dimensions{Size: image.Pt(nw, btnH)}
		})
	})
}

// --- Playlist detail table with per-row remove buttons ---

func (u *UI) playlistSongsTableWidget(playlist subsonic.PlaylistWithSongs, th uiTheme, snap appcore.Snapshot) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		gtx.Constraints.Min.X = W
		removeW := gtx.Dp(unit.Dp(38))
		tableW := W - removeW
		if tableW < gtx.Dp(unit.Dp(220)) {
			tableW = W
			removeW = 0
		}
		headH := gtx.Dp(unit.Dp(38))
		rowH := gtx.Dp(unit.Dp(40))
		withRect(gtx, image.Rect(0, 0, tableW, headH), func(hg layout.Context) layout.Dimensions {
			u.trackHeadStyled(hg, false)
			return layout.Dimensions{Size: image.Pt(tableW, headH)}
		})
		totalH := headH + len(playlist.Entries)*rowH
		startIdx, endIdx := u.cullItems(len(playlist.Entries), headH, rowH, virtualListBufferRows)
		for idx := startIdx; idx < endIdx; idx++ {
			song := playlist.Entries[idx]
			y := headH + idx*rowH
			withRect(gtx, image.Rect(0, y, tableW, y+rowH), func(rg layout.Context) layout.Dimensions {
				u.trackRowEx(rg, fmt.Sprintf("playlist:%s:%d", playlist.ID, idx), song, idx+1, th, snap, func() {
					u.core.PlayList(playlist.Entries, idx, false)
				}, true)
				return layout.Dimensions{Size: image.Pt(tableW, rowH)}
			})
			if removeW > 0 {
				bs := gtx.Dp(unit.Dp(28))
				bx := tableW + (removeW-bs)/2
				by := y + (rowH-bs)/2
				withRect(gtx, image.Rect(bx, by, bx+bs, by+bs), func(bg layout.Context) layout.Dimensions {
					u.button(bg, fmt.Sprintf("playlist:remove:%s:%d", playlist.ID, idx), buttonSpec{
						Icon:        "close",
						IconSize:    14,
						W:           bs,
						H:           bs,
						Flat:        true,
						HasIconTint: true,
						IconTint:    colMuted,
					}, th, func() {
						u.core.RemovePlaylistIndexes(playlist.ID, []int{idx})
					})
					return layout.Dimensions{Size: image.Pt(bs, bs)}
				})
			}
		}
		return layout.Dimensions{Size: image.Pt(W, totalH)}
	}
}
