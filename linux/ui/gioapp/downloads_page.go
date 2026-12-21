package gioapp

import (
	"fmt"
	"image"
	"image/color"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/downloads"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/layout"
	"gioui.org/unit"
)

var colorErrorText = color.NRGBA{R: 0xFF, G: 0x8A, B: 0x9A, A: 0xFF}

const downloadsDeleteConfirmWindow = 3 * time.Second

func (u *UI) clearDownloadsDeleteConfirm() {
	u.downloadsConfirmDeleteAll = false
	u.downloadsConfirmDeadline = time.Time{}
}

func (u *UI) expireDownloadsDeleteConfirm(now time.Time) {
	if !u.downloadsConfirmDeleteAll || u.downloadsConfirmDeadline.IsZero() {
		return
	}
	if !now.Before(u.downloadsConfirmDeadline) {
		u.clearDownloadsDeleteConfirm()
	}
}

func formatBytes(n int64) string {
	if n < 0 {
		n = 0
	}
	const unit = 1024
	if n < unit {
		return fmt.Sprintf("%d B", n)
	}
	units := []string{"KB", "MB", "GB", "TB"}
	div := int64(unit)
	exp := 0
	for n/div >= unit && exp < len(units)-1 {
		div *= unit
		exp++
	}
	return fmt.Sprintf("%.1f %s", float64(n)/float64(div), units[exp])
}

func downloadJobProgress(job downloads.Job) float32 {
	p := float32(job.Progress)
	if (p <= 0 || p != p) && job.TotalBytes > 0 && job.DoneBytes > 0 {
		p = float32(float64(job.DoneBytes) / float64(job.TotalBytes))
	}
	if p != p || p < 0 {
		p = 0
	} else if p > 1 {
		p = 1
	}
	return p
}

func downloadStatusText(job downloads.Job, prog float32) string {
	pct := int(prog*100 + 0.5)
	switch job.Status {
	case downloads.StatusWaiting:
		if pct > 0 {
			return i18n.T("Waiting") + fmt.Sprintf(" · %d%%", pct)
		}
		return i18n.T("Waiting")
	case downloads.StatusDownloading:
		s := i18n.T("Downloading") + fmt.Sprintf(" · %d%%", pct)
		if job.TotalBytes > 0 {
			s += " · " + formatBytes(job.DoneBytes) + " / " + formatBytes(job.TotalBytes)
		} else if job.DoneBytes > 0 {
			s += " · " + formatBytes(job.DoneBytes)
		}
		return s
	case downloads.StatusPaused:
		s := i18n.T("Paused")
		if pct > 0 {
			s += fmt.Sprintf(" · %d%%", pct)
		}
		if job.TotalBytes > 0 {
			s += " · " + formatBytes(job.DoneBytes) + " / " + formatBytes(job.TotalBytes)
		}
		return s
	case downloads.StatusCompleted:
		s := i18n.T("Completed")
		if job.DoneBytes > 0 {
			s += " · " + formatBytes(job.DoneBytes)
		}
		return s
	case downloads.StatusFailed:
		return i18n.T("Failed")
	case downloads.StatusCancelled:
		return i18n.T("Cancelled")
	default:
		if job.Status == "" {
			return ""
		}
		return string(job.Status)
	}
}

// downloadJobForSong returns the completed download job for a song, if any.
func downloadJobForSong(snap appcore.Snapshot, songID string) (downloads.Job, bool) {
	if songID == "" {
		return downloads.Job{}, false
	}
	for _, job := range snap.Downloads {
		if job.Status != downloads.StatusCompleted {
			continue
		}
		if job.SongID == songID || job.ID == songID {
			return job, true
		}
	}
	return downloads.Job{}, false
}

// songForDownloadJob returns the library song for a completed job, or a
// metadata-only fallback when the library has not been loaded yet.
func songForDownloadJob(job downloads.Job, snap appcore.Snapshot) subsonic.Song {
	if job.SongID != "" {
		for _, s := range snap.LibrarySongs {
			if s.ID == job.SongID {
				return s
			}
		}
	}
	id := job.SongID
	if id == "" {
		id = job.ID
	}
	return subsonic.Song{
		ID:       id,
		Title:    job.Title,
		Artist:   job.Artist,
		Album:    job.Album,
		CoverArt: job.CoverArt,
		Duration: job.Duration,
		Suffix:   job.Suffix,
	}
}

func (u *UI) downloadsBody(snap appcore.Snapshot, th uiTheme) layout.Widget {
	jobs := snap.Downloads
	stats := snap.DownloadStats
	total := stats.Total
	if total < len(jobs) {
		total = len(jobs)
	}
	var activeJobs []downloads.Job
	var downloadedSongs []subsonic.Song
	for _, job := range jobs {
		if job.Status == downloads.StatusCompleted {
			downloadedSongs = append(downloadedSongs, songForDownloadJob(job, snap))
		} else {
			activeJobs = append(activeJobs, job)
		}
	}
	header := u.pageHeaderWithActions(i18n.T("Downloads"), "", 180, 38, func(gtx layout.Context) layout.Dimensions {
		u.expireDownloadsDeleteConfirm(gtx.Now)
		W := gtx.Constraints.Max.X
		H := gtx.Constraints.Max.Y
		if W <= 0 {
			W = gtx.Dp(unit.Dp(180))
		}
		if H <= 0 {
			H = gtx.Dp(unit.Dp(38))
		}
		deleteLabel := i18n.T("Delete all")
		if u.downloadsConfirmDeleteAll {
			deleteLabel = i18n.T("Confirm?")
		}
		withRect(gtx, image.Rect(0, 0, W, H), func(bg layout.Context) layout.Dimensions {
			u.button(bg, "downloads:delete-all", buttonSpec{
				Label:    deleteLabel,
				W:        W,
				H:        H,
				Accent:   u.downloadsConfirmDeleteAll,
				Flat:     !u.downloadsConfirmDeleteAll,
				Disabled: total == 0,
				TextSize: 14,
			}, th, func() {
				if u.downloadsConfirmDeleteAll {
					u.clearDownloadsDeleteConfirm()
					u.core.DownloadDeleteAll()
				} else {
					u.downloadsConfirmDeleteAll = true
					u.downloadsConfirmDeadline = gtx.Now.Add(downloadsDeleteConfirmWindow)
				}
			})
			return layout.Dimensions{Size: image.Pt(W, H)}
		})
		return layout.Dimensions{Size: image.Pt(W, H)}
	})

	children := []layout.Widget{header}
	if total == 0 || (len(activeJobs) == 0 && len(downloadedSongs) == 0) {
		children = append(children, u.downloadsEmptyWidget(th))
		return u.vstack(14, children...)
	}
	children = append(children, u.downloadsSummaryWidget(snap, th), u.vspace(2))
	if len(activeJobs) > 0 {
		children = append(children, func(gtx layout.Context) layout.Dimensions {
			W := gtx.Constraints.Max.X
			if W <= 0 {
				W = gtx.Constraints.Min.X
			}
			gtx.Constraints.Min.X = W
			gap := gtx.Dp(unit.Dp(12))
			heights := make([]int, len(activeJobs))
			offsets := make([]int, len(activeJobs))
			totalH := 0
			for i, job := range activeJobs {
				h := u.downloadCardHeight(gtx, W, job)
				heights[i] = h
				offsets[i] = totalH
				totalH += h + gap
			}
			if len(activeJobs) > 0 {
				totalH -= gap
			}
			start, end := 0, len(activeJobs)
			if u.renderViewportActive {
				viewTop := u.renderViewportOff - u.layoutOriginY
				viewBottom := viewTop + u.renderViewportH
				first, last := len(activeJobs), -1
				for i, h := range heights {
					top := offsets[i]
					if top+h > viewTop && top < viewBottom {
						if first == len(activeJobs) {
							first = i
						}
						last = i
					}
				}
				if last < 0 {
					return layout.Dimensions{Size: image.Pt(W, totalH)}
				}
				start = first - virtualListBufferRows
				if start < 0 {
					start = 0
				}
				end = last + 1 + virtualListBufferRows
				if end > len(activeJobs) {
					end = len(activeJobs)
				}
			}
			for i := start; i < end; i++ {
				j := activeJobs[i]
				y := offsets[i]
				h := heights[i]
				withRect(gtx, image.Rect(0, y, W, y+h), func(cg layout.Context) layout.Dimensions {
					u.downloadJobCard(cg, j, i, snap, th)
					return layout.Dimensions{Size: image.Pt(W, h)}
				})
			}
			return layout.Dimensions{Size: image.Pt(W, totalH)}
		})
	}
	if len(downloadedSongs) > 0 {
		children = append(children, u.sectionTitle(i18n.T("Downloaded Songs")))
		children = append(children, u.songTableWidget("downloads:songs", downloadedSongs, false, th, snap, func(idx int) {
			u.core.PlayList(downloadedSongs, idx, false)
		}))
	}
	return u.vstack(14, children...)
}

func (u *UI) downloadsSummaryWidget(snap appcore.Snapshot, th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		gtx.Constraints.Min.X = W
		stats := snap.DownloadStats
		bytesValue := formatBytes(stats.DoneBytes)
		if stats.TotalBytes > 0 {
			bytesValue += " / " + formatBytes(stats.TotalBytes)
		}
		items := []struct {
			label string
			value string
		}{
			{i18n.T("Completed"), fmt.Sprintf("%d / %d", stats.Completed, stats.Total)},
			{i18n.T("Active downloads"), fmt.Sprintf("%d", stats.Active)},
			{i18n.T("Failed"), fmt.Sprintf("%d", stats.Failed)},
			{i18n.T("Downloaded"), bytesValue},
		}
		pad := gtx.Dp(unit.Dp(16))
		cols := 4
		if W < gtx.Dp(unit.Dp(640)) {
			cols = 2
		}
		rows := (len(items) + cols - 1) / cols
		cellH := gtx.Dp(unit.Dp(50))
		H := pad*2 + rows*cellH
		glassPanel(gtx, image.Rect(0, 0, W, H), 16)
		cellW := (W - 2*pad) / cols
		for i, it := range items {
			x := pad + (i%cols)*cellW
			y := pad + (i/cols)*cellH
			valueSize := unit.Sp(22)
			if len([]rune(it.value)) > 14 {
				valueSize = unit.Sp(15)
			}
			u.drawTextRow(gtx, image.Rect(x, y, x+cellW-8, y+gtx.Dp(unit.Dp(18))), it.label, textOptions{size: 11, color: colMuted})
			u.drawTextRow(gtx, image.Rect(x, y+gtx.Dp(unit.Dp(17)), x+cellW-8, y+cellH), it.value, textOptions{size: valueSize, color: colText, bold: true})
		}
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) downloadsEmptyWidget(th uiTheme) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		W := gtx.Constraints.Max.X
		if W <= 0 {
			W = gtx.Constraints.Min.X
		}
		gtx.Constraints.Min.X = W
		H := gtx.Dp(unit.Dp(138))
		glassPanel(gtx, image.Rect(0, 0, W, H), 16)
		pad := gtx.Dp(unit.Dp(24))
		u.drawTextRect(gtx, image.Rect(pad, gtx.Dp(unit.Dp(26)), W-pad, gtx.Dp(unit.Dp(52))),
			i18n.T("No downloads yet"), textOptions{size: 20, color: colText, bold: true})
		u.drawTextRect(gtx, image.Rect(pad, gtx.Dp(unit.Dp(58)), W-pad, H-gtx.Dp(unit.Dp(18))),
			i18n.T("Download songs, albums, or playlists to listen offline."), textOptions{size: 14, color: colTextDim, wrapWords: true, maxLines: 2})
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
}

func (u *UI) downloadCardHeight(gtx layout.Context, W int, job downloads.Job) int {
	wide := W >= gtx.Dp(unit.Dp(720))
	failedWithError := job.Status == downloads.StatusFailed && strings.TrimSpace(job.Error) != ""
	h := float32(100)
	if !wide {
		h = 146
	}
	if failedWithError {
		if wide {
			h = 116
		} else {
			h = 164
		}
	}
	return gtx.Dp(unit.Dp(h))
}

func (u *UI) downloadJobActions(gtx layout.Context, job downloads.Job, keyID string, snap appcore.Snapshot) ([]buttonSpec, []string, []func()) {
	H := gtx.Dp(unit.Dp(32))
	var specs []buttonSpec
	var keys []string
	var fns []func()
	add := func(suffix string, spec buttonSpec, fn func()) {
		spec.H = H
		spec.TextSize = 13
		specs = append(specs, spec)
		keys = append(keys, "download:"+keyID+":"+suffix)
		fns = append(fns, fn)
	}
	switch job.Status {
	case downloads.StatusDownloading, downloads.StatusWaiting:
		add("pause", buttonSpec{Label: i18n.T("Pause"), Icon: "pause", IconSize: 14, W: gtx.Dp(unit.Dp(90))}, func() {
			u.clearDownloadsDeleteConfirm()
			u.core.DownloadPause(job.ID)
		})
		add("cancel", buttonSpec{Label: i18n.T("Cancel"), W: gtx.Dp(unit.Dp(86)), Flat: true}, func() {
			u.clearDownloadsDeleteConfirm()
			u.core.DownloadCancel(job.ID)
		})
	case downloads.StatusPaused:
		add("resume", buttonSpec{Label: i18n.T("Resume"), Icon: "play", IconSize: 14, W: gtx.Dp(unit.Dp(98))}, func() {
			u.clearDownloadsDeleteConfirm()
			u.core.DownloadResume(job.ID)
		})
		add("cancel", buttonSpec{Label: i18n.T("Cancel"), W: gtx.Dp(unit.Dp(86)), Flat: true}, func() {
			u.clearDownloadsDeleteConfirm()
			u.core.DownloadCancel(job.ID)
		})
	case downloads.StatusFailed, downloads.StatusCancelled:
		add("retry", buttonSpec{Label: i18n.T("Retry"), Icon: "repeat", IconSize: 14, W: gtx.Dp(unit.Dp(94))}, func() {
			u.clearDownloadsDeleteConfirm()
			u.core.DownloadRetry(job.ID)
		})
		add("remove", buttonSpec{Label: i18n.T("Remove"), W: gtx.Dp(unit.Dp(92)), Flat: true}, func() {
			u.clearDownloadsDeleteConfirm()
			u.core.DownloadRemove(job.ID, false)
		})
	case downloads.StatusCompleted:
		add("play", buttonSpec{Label: i18n.T("Play"), Icon: "play", IconSize: 14, W: gtx.Dp(unit.Dp(82)), Accent: true}, func() {
			u.playDownloadedJob(job, snap)
		})
		add("remove", buttonSpec{Label: i18n.T("Remove Download"), W: gtx.Dp(unit.Dp(150)), Flat: true}, func() {
			u.clearDownloadsDeleteConfirm()
			u.core.DownloadRemove(job.ID, true)
		})
	default:
		add("remove", buttonSpec{Label: i18n.T("Remove"), W: gtx.Dp(unit.Dp(92)), Flat: true}, func() {
			u.clearDownloadsDeleteConfirm()
			u.core.DownloadRemove(job.ID, false)
		})
	}
	return specs, keys, fns
}

func (u *UI) downloadJobCard(gtx layout.Context, job downloads.Job, idx int, snap appcore.Snapshot, th uiTheme) layout.Dimensions {
	W := gtx.Constraints.Max.X
	if W <= 0 {
		W = gtx.Constraints.Min.X
	}
	gtx.Constraints.Min.X = W
	cardH := u.downloadCardHeight(gtx, W, job)
	wide := W >= gtx.Dp(unit.Dp(720))
	glassPanel(gtx, image.Rect(0, 0, W, cardH), 16)

	keyID := job.ID
	if keyID == "" {
		keyID = fmt.Sprintf("idx-%d", idx)
	}
	pad := gtx.Dp(unit.Dp(16))
	coverSize := gtx.Dp(unit.Dp(60))
	coverY := pad
	if wide {
		coverY = (cardH - coverSize) / 2
	}
	title := job.Title
	if title == "" {
		title = i18n.T("Unknown title")
	}
	coverKey := job.SongID
	if coverKey == "" {
		coverKey = job.ID
	}
	if coverKey == "" {
		coverKey = title
	}
	coverID := job.CoverArt
	if coverID == "" {
		coverID = coverKey
	}
	withRect(gtx, image.Rect(pad, coverY, pad+coverSize, coverY+coverSize), func(cg layout.Context) layout.Dimensions {
		u.drawCover(cg, title, coverKey, coverID, coverSize, cg.Dp(unit.Dp(9)))
		return layout.Dimensions{Size: image.Pt(coverSize, coverSize)}
	})

	specs, keys, fns := u.downloadJobActions(gtx, job, keyID, snap)
	btnH := gtx.Dp(unit.Dp(32))
	gap := gtx.Dp(unit.Dp(8))
	actionsW := 0
	for _, sp := range specs {
		actionsW += sp.W
	}
	if len(specs) > 1 {
		actionsW += gap * (len(specs) - 1)
	}
	textX := pad + coverSize + gtx.Dp(unit.Dp(14))
	textRight := W - pad
	if wide {
		textRight = W - pad - actionsW - gtx.Dp(unit.Dp(14))
		if textRight < textX+gtx.Dp(unit.Dp(140)) {
			textRight = W - pad
		}
	}
	metaParts := make([]string, 0, 2)
	if job.Artist != "" {
		metaParts = append(metaParts, job.Artist)
	}
	if job.Album != "" {
		metaParts = append(metaParts, job.Album)
	}
	meta := strings.Join(metaParts, " · ")
	if meta == "" {
		meta = i18n.T("Unknown artist")
	}
	titleY := pad
	if wide {
		titleY = pad + gtx.Dp(unit.Dp(2))
	}
	u.drawTextRow(gtx, image.Rect(textX, titleY, textRight, titleY+gtx.Dp(unit.Dp(22))), title, textOptions{size: 15, color: colText, bold: true})
	u.drawTextRow(gtx, image.Rect(textX, titleY+gtx.Dp(unit.Dp(21)), textRight, titleY+gtx.Dp(unit.Dp(38))), meta, textOptions{size: 13, color: colTextDim})

	prog := downloadJobProgress(job)
	statusText := downloadStatusText(job, prog)
	statusColor := colTextDim
	if job.Status == downloads.StatusCompleted {
		statusColor = th.accent
	} else if job.Status == downloads.StatusFailed {
		statusColor = colorErrorText
	}
	statusY := titleY + gtx.Dp(unit.Dp(40))
	u.drawTextRow(gtx, image.Rect(textX, statusY, textRight, statusY+gtx.Dp(unit.Dp(18))), statusText, textOptions{size: 12, color: statusColor})

	failedWithError := job.Status == downloads.StatusFailed && strings.TrimSpace(job.Error) != ""
	if failedWithError {
		errText := i18n.Tf("Download failed: %s", strings.TrimSpace(job.Error))
		u.drawTextRow(gtx, image.Rect(textX, statusY+gtx.Dp(unit.Dp(17)), textRight, statusY+gtx.Dp(unit.Dp(36))), errText, textOptions{size: 12, color: colorErrorText})
	}
	showProgress := job.Status == downloads.StatusDownloading || (job.Status == downloads.StatusPaused && prog > 0) || (job.Status == downloads.StatusWaiting && prog > 0)
	if showProgress && textRight > textX+20 {
		barH := gtx.Dp(unit.Dp(6))
		if barH < 4 {
			barH = 4
		}
		barY := statusY + gtx.Dp(unit.Dp(22))
		barW := textRight - textX
		fillRRect(gtx, image.Rect(textX, barY, textRight, barY+barH), barH/2, whiteA(0x22))
		fillW := int(prog * float32(barW))
		if fillW > 0 {
			fillRRect(gtx, image.Rect(textX, barY, textX+fillW, barY+barH), barH/2, th.accent)
		}
	}

	ax := pad
	ay := cardH - pad - btnH
	if wide {
		ax = W - pad - actionsW
		ay = (cardH - btnH) / 2
	}
	for i, sp := range specs {
		idx := i
		w := sp.W
		withRect(gtx, image.Rect(ax, ay, ax+w, ay+btnH), func(bg layout.Context) layout.Dimensions {
			var fn func()
			if idx < len(fns) {
				fn = fns[idx]
			}
			u.button(bg, keys[idx], sp, th, fn)
			return layout.Dimensions{Size: image.Pt(w, btnH)}
		})
		ax += w + gap
	}
	return layout.Dimensions{Size: image.Pt(W, cardH)}
}

func (u *UI) playDownloadedJob(job downloads.Job, snap appcore.Snapshot) {
	u.core.PlayList([]subsonic.Song{songForDownloadJob(job, snap)}, 0, false)
}
