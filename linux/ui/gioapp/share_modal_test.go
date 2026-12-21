package gioapp

import (
	"image"
	"testing"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/internal/songlink"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"

	"gioui.org/f32"
	"gioui.org/io/input"
	"gioui.org/io/pointer"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/unit"
)

func TestDrawShareModalLayoutsRowsAndCloses(t *testing.T) {
	defer applyThemePalette(false)
	song := subsonic.Song{ID: "s1", Title: "Cool Song", Artist: "Alesso"}
	links := songlink.SongLinks{
		PageURL:    "https://song.link/i/99",
		Spotify:    &songlink.PlatformLink{URL: "https://open.spotify.com/search/Cool", IsSearch: true},
		AppleMusic: &songlink.PlatformLink{URL: "https://music.apple.com/x"},
	}
	for _, tc := range []struct {
		name       string
		appearance string
		w, h       int
		loading    bool
	}{
		{name: "loading", appearance: "dark", w: 900, h: 700, loading: true},
		{name: "loaded", appearance: "dark", w: 900, h: 700},
		{name: "light", appearance: "light", w: 900, h: 700},
		{name: "narrow", appearance: "dark", w: 360, h: 480},
	} {
		t.Run(tc.name, func(t *testing.T) {
			u, core := newTrackInfoTestUI(t)
			u.shareOpen = true
			u.shareSong = song
			snap := core.Snapshot()
			snap.Cfg.Appearance = tc.appearance
			snap.Share = appcore.ShareState{SongID: song.ID, Loading: tc.loading, Links: links}
			th := makeTheme(snap)
			u.frameID++
			var ops op.Ops
			gtx := layout.Context{
				Ops:         &ops,
				Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
				Constraints: layout.Exact(image.Pt(tc.w, tc.h)),
			}
			u.drawShareModal(gtx, snap, th, tc.w, tc.h)
			if u.clicks["sharemodal:done"] == nil {
				t.Fatal("Done button was not laid out")
			}
			if u.clicks["sharemodal:backdrop"] == nil {
				t.Fatal("backdrop was not laid out")
			}
			if !tc.loading && u.clicks["share:copy:spotify"] == nil {
				t.Fatal("copy button was not laid out")
			}
			rect := modalRect(tc.w, tc.h, 460, 540)
			if rect.Min.X < 0 || rect.Min.Y < 0 || rect.Max.X > tc.w || rect.Max.Y > tc.h {
				t.Fatalf("modal rect %v does not fit in %dx%d", rect, tc.w, tc.h)
			}
		})
	}
}

func TestShareModalCopyButtonCopiesWithoutOpeningRow(t *testing.T) {
	defer applyThemePalette(false)
	song := subsonic.Song{ID: "s1", Title: "Cool Song", Artist: "Alesso"}
	u, core := newTrackInfoTestUI(t)
	u.shareOpen = true
	u.shareSong = song
	snap := core.Snapshot()
	snap.Share = appcore.ShareState{
		SongID: song.ID,
		Links: songlink.SongLinks{
			Spotify: &songlink.PlatformLink{URL: "https://open.spotify.com/search/Cool", IsSearch: true},
		},
	}
	th := makeTheme(snap)
	const W, H = 900, 700
	rect := modalRect(W, H, 460, 540)
	// First row copy button: panel pad 16 + row copy right inset 12 + 32/2.
	copyAt := f32.Pt(float32(rect.Min.X+460-16-12-16), float32(rect.Min.Y+40+4+28))
	var router input.Router
	render := func() {
		u.frameID++
		var ops op.Ops
		gtx := layout.Context{
			Ops:         &ops,
			Source:      router.Source(),
			Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
			Constraints: layout.Exact(image.Pt(W, H)),
		}
		u.drawShareModal(gtx, snap, th, W, H)
		router.Frame(&ops)
	}
	render()
	router.Queue(pointer.Event{Kind: pointer.Press, Source: pointer.Mouse, Buttons: pointer.ButtonPrimary, Position: copyAt})
	render()
	router.Queue(pointer.Event{Kind: pointer.Release, Source: pointer.Mouse, Buttons: pointer.ButtonPrimary, Position: copyAt})
	render()
	got := core.Snapshot()
	if got.ClipboardText != "https://open.spotify.com/search/Cool" {
		t.Fatalf("clipboard = %q", got.ClipboardText)
	}
	if u.shareCopiedPlatform != "spotify" {
		t.Fatalf("copied platform = %q", u.shareCopiedPlatform)
	}
}

func TestSharePlatformIconAssetsEmbedded(t *testing.T) {
	u := &UI{images: newImageStore()}
	for _, row := range sharePlatformRows(songlink.SongLinks{}) {
		asset := sharePlatformIconAsset(row.icon)
		if asset == "" {
			t.Fatalf("no asset mapped for %q", row.icon)
		}
		if e := u.images.embeddedAsset(asset); e == nil {
			t.Fatalf("embedded asset %q failed to load", asset)
		} else if e.size.X <= 0 || e.size.Y <= 0 {
			t.Fatalf("asset %q has empty size", asset)
		}
	}
}

func TestShareModalAlbumAndArtistHideUniversalRow(t *testing.T) {
	defer applyThemePalette(false)
	links := songlink.SongLinks{
		Spotify:    &songlink.PlatformLink{URL: "https://open.spotify.com/search/x", IsSearch: true},
		AppleMusic: &songlink.PlatformLink{URL: "https://music.apple.com/x"},
	}
	for _, tc := range []struct {
		kind string
		id   string
	}{
		{kind: "album", id: "al1"},
		{kind: "artist", id: "ar1"},
	} {
		t.Run(tc.kind, func(t *testing.T) {
			u, core := newTrackInfoTestUI(t)
			u.shareOpen = true
			u.shareKind = tc.kind
			if tc.kind == "album" {
				u.shareAlbum = subsonic.Album{ID: tc.id, Name: "Album", Artist: "Artist"}
			} else {
				u.shareArtist = subsonic.Artist{ID: tc.id, Name: "Artist"}
			}
			snap := core.Snapshot()
			snap.Share = appcore.ShareState{Kind: tc.kind, TargetID: tc.id, Links: links}
			th := makeTheme(snap)
			u.frameID++
			var ops op.Ops
			gtx := layout.Context{
				Ops:         &ops,
				Metric:      unit.Metric{PxPerDp: 1, PxPerSp: 1},
				Constraints: layout.Exact(image.Pt(900, 700)),
			}
			u.drawShareModal(gtx, snap, th, 900, 700)
			if u.clicks["sharemodal:done"] == nil {
				t.Fatal("Done button was not laid out")
			}
			if u.clicks["share:open:spotify"] == nil {
				t.Fatal("platform row was not laid out")
			}
			if u.clicks["share:open:universal"] != nil {
				t.Fatal("universal row should be hidden for album/artist shares")
			}
		})
	}
}
