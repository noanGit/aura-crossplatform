package gioapp

import (
	"context"
	"image"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/updater"
	"github.com/noanGit/aura-crossplatform/linux/ui/i18n"

	"gioui.org/layout"
	"gioui.org/unit"
)

type updateEventKind int

const (
	updateEventFound updateEventKind = iota
	updateEventProgress
	updateEventFailed
	updateEventInstalled
)

type updateEvent struct {
	kind    updateEventKind
	release *updater.Release
	percent int
	err     error
}

type updateUIState struct {
	checkStarted  bool
	events        chan updateEvent
	release       *updater.Release
	modalOpen     bool
	downloading   bool
	progress      int
	errMsg        string
	quitRequested bool
}

func newUpdateUIState() updateUIState {
	return updateUIState{events: make(chan updateEvent, 16)}
}

func (u *UI) sendUpdateEvent(ev updateEvent, blocking bool) {
	if u.update.events == nil {
		return
	}
	if blocking {
		u.update.events <- ev
		u.requestRedraw()
		return
	}
	select {
	case u.update.events <- ev:
		u.requestRedraw()
	default:
	}
}

// maybeStartUpdateCheck polls GitHub once per launch on Windows. It runs in
// the background so startup and UI rendering never wait for the network.
func (u *UI) maybeStartUpdateCheck() {
	if u.update.checkStarted || !updater.Supported() {
		return
	}
	u.update.checkStarted = true
	if u.update.events == nil {
		u.update.events = make(chan updateEvent, 16)
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		rel, err := updater.CheckLatest(ctx, nil, updater.DefaultReleaseAPI, appcore.AppVersion)
		if err != nil || rel == nil {
			return
		}
		u.sendUpdateEvent(updateEvent{kind: updateEventFound, release: rel}, true)
	}()
}

func (u *UI) pollUpdateEvents() {
	for {
		select {
		case ev := <-u.update.events:
			switch ev.kind {
			case updateEventFound:
				if ev.release != nil && u.update.release == nil {
					u.update.release = ev.release
					u.update.modalOpen = true
					u.update.downloading = false
					u.update.progress = 0
					u.update.errMsg = ""
				}
			case updateEventProgress:
				if u.update.downloading {
					u.update.progress = ev.percent
				}
			case updateEventFailed:
				u.update.downloading = false
				u.update.progress = 0
				if ev.err != nil {
					u.update.errMsg = ev.err.Error()
				}
			case updateEventInstalled:
				u.update.downloading = false
				u.update.quitRequested = true
			}
		default:
			return
		}
	}
}

func (u *UI) startUpdateDownload() {
	if u.update.downloading || u.update.release == nil {
		return
	}
	rel := *u.update.release
	u.update.downloading = true
	u.update.progress = 0
	u.update.errMsg = ""
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Minute)
		defer cancel()
		lastPercent := -1
		err := updater.Install(ctx, nil, rel, func(done, total int64) {
			pct := 0
			if total > 0 {
				pct = int(done * 100 / total)
				if done < total && pct > 99 {
					pct = 99
				}
				if done >= total {
					pct = 100
				}
			}
			if pct != lastPercent {
				lastPercent = pct
				u.sendUpdateEvent(updateEvent{kind: updateEventProgress, percent: pct}, false)
			}
		})
		if err != nil {
			u.sendUpdateEvent(updateEvent{kind: updateEventFailed, err: err}, true)
			return
		}
		u.sendUpdateEvent(updateEvent{kind: updateEventInstalled}, true)
	}()
}

func (u *UI) drawUpdateModal(gtx layout.Context, th uiTheme, W, H int) {
	rel := u.update.release
	if !u.update.modalOpen || rel == nil {
		return
	}
	downloading := u.update.downloading
	u.drawScrim(gtx, W, H, 0.55)
	u.drawModalBackdrop(gtx, "updatemodal:backdrop", W, H, func() {
		if !downloading {
			u.update.modalOpen = false
			u.update.errMsg = ""
		}
	})
	pw := gtx.Dp(unit.Dp(500))
	ph := gtx.Dp(unit.Dp(278))
	rect := modalRect(W, H, pw, ph)
	u.modalPanel(gtx, "updatemodal:panel", rect, func(pg layout.Context) {
		pw, ph := rect.Dx(), rect.Dy()
		pad := pg.Dp(unit.Dp(24))
		u.drawTextFlow(pg, pad, pad, pw-2*pad, i18n.T("Update Available"), textOptions{size: 34, color: colText, heading: true})
		btnH := pg.Dp(unit.Dp(36))
		by := ph - pad - btnH
		bodyTop := pad + pg.Dp(unit.Dp(52))
		bodyBottom := by - pg.Dp(unit.Dp(18))
		if downloading {
			bodyBottom = by - pg.Dp(unit.Dp(34))
		}
		body := i18n.Tf("A new version of Aura Crossplatform is available: v%s (current: v%s). Download it now? Aura Crossplatform will restart after installing.", rel.Version, appcore.AppVersion)
		bodyCol := colTextDim
		if u.update.errMsg != "" {
			body = i18n.Tf("Update failed: %s", u.update.errMsg)
			bodyCol = colText
		} else if downloading {
			body = i18n.Tf("Downloading update... %d%%", u.update.progress)
		}
		if bodyBottom > bodyTop {
			u.drawTextRect(pg, image.Rect(pad, bodyTop, pw-pad, bodyBottom), body, textOptions{size: 14, color: bodyCol, wrapWords: true, maxLines: 4})
		}
		if downloading {
			bar := image.Rect(pad, by-pg.Dp(unit.Dp(18)), pw-pad, by-pg.Dp(unit.Dp(10)))
			fillRRect(pg, bar, bar.Dy()/2, whiteA(0x1E))
			fillW := int(float32(bar.Dx()) * clampF(float32(u.update.progress)/100, 0, 1))
			if fillW > 0 {
				fillRRect(pg, image.Rect(bar.Min.X, bar.Min.Y, bar.Min.X+fillW, bar.Max.Y), bar.Dy()/2, th.accent)
			}
			label := i18n.Tf("Downloading... %d%%", u.update.progress)
			bw := pg.Dp(unit.Dp(190))
			withRect(pg, image.Rect(pw-pad-bw, by, pw-pad, by+btnH), func(bg layout.Context) layout.Dimensions {
				u.button(bg, "updatemodal:downloading", buttonSpec{Label: label, W: bw, H: btnH, Accent: true, Disabled: true, TextSize: 13}, th, nil)
				return layout.Dimensions{Size: image.Pt(bw, btnH)}
			})
			return
		}
		actionLabel := i18n.T("Download")
		actionKey := "updatemodal:download"
		action := func() { u.startUpdateDownload() }
		if u.update.errMsg != "" {
			actionLabel = i18n.T("Retry")
			actionKey = "updatemodal:retry"
		} else if rel.Asset.URL == "" {
			actionLabel = i18n.T("Open Release Page")
			actionKey = "updatemodal:open"
			action = func() {
				if rel.PageURL != "" {
					_ = u.core.OpenURL(rel.PageURL)
				}
				u.update.modalOpen = false
				u.update.errMsg = ""
			}
		}
		actionW := pg.Dp(unit.Dp(120))
		if actionLabel == i18n.T("Open Release Page") {
			actionW = pg.Dp(unit.Dp(170))
		}
		laterW := pg.Dp(unit.Dp(92))
		gap := pg.Dp(unit.Dp(10))
		laterX := pw - pad - actionW - gap - laterW
		actionX := pw - pad - actionW
		withRect(pg, image.Rect(laterX, by, laterX+laterW, by+btnH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, "updatemodal:later", buttonSpec{Label: i18n.T("Later"), W: laterW, H: btnH, Flat: true}, th, func() {
				u.update.modalOpen = false
				u.update.errMsg = ""
			})
			return layout.Dimensions{Size: image.Pt(laterW, btnH)}
		})
		withRect(pg, image.Rect(actionX, by, actionX+actionW, by+btnH), func(bg layout.Context) layout.Dimensions {
			u.button(bg, actionKey, buttonSpec{Label: actionLabel, W: actionW, H: btnH, Accent: true, TextSize: 13}, th, action)
			return layout.Dimensions{Size: image.Pt(actionW, btnH)}
		})
	})
}
