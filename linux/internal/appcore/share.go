package appcore

import (
	"context"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/songlink"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

// ShareSong opens the async link resolution for the Share sheet. The result
// lands in Snapshot.Share, tagged with the song id so a late reply for a
// previously opened song cannot replace the current sheet's links.
func (a *App) ShareSong(song subsonic.Song) {
	title := strings.TrimSpace(song.Title)
	if title == "" {
		return
	}
	a.mu.Lock()
	seq := a.shareSeq + 1
	a.shareSeq = seq
	a.share = ShareState{Kind: "song", TargetID: song.ID, SongID: song.ID, Loading: true}
	svc := a.songLinks
	a.mu.Unlock()
	if svc == nil {
		svc = songlink.NewService()
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		links := svc.FetchLinks(ctx, title, song.Artist)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.shareSeq != seq {
			return
		}
		a.share = ShareState{Kind: "song", TargetID: song.ID, SongID: song.ID, Loading: false, Links: links}
	}()
}

// ShareAlbum opens the async link resolution for an album's Share sheet.
func (a *App) ShareAlbum(album subsonic.Album) {
	name := strings.TrimSpace(album.Name)
	if name == "" {
		return
	}
	artist := strings.TrimSpace(album.Artist)
	if artist == "" && len(album.Artists) > 0 {
		artist = strings.TrimSpace(album.Artists[0].Name)
	}
	a.mu.Lock()
	seq := a.shareSeq + 1
	a.shareSeq = seq
	a.share = ShareState{Kind: "album", TargetID: album.ID, Loading: true}
	svc := a.songLinks
	a.mu.Unlock()
	if svc == nil {
		svc = songlink.NewService()
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		links := svc.FetchAlbumLinks(ctx, name, artist)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.shareSeq != seq {
			return
		}
		a.share = ShareState{Kind: "album", TargetID: album.ID, Loading: false, Links: links}
	}()
}

// ShareArtist opens the async link resolution for an artist's Share sheet.
func (a *App) ShareArtist(artist subsonic.Artist) {
	name := strings.TrimSpace(artist.Name)
	if name == "" {
		return
	}
	a.mu.Lock()
	seq := a.shareSeq + 1
	a.shareSeq = seq
	a.share = ShareState{Kind: "artist", TargetID: artist.ID, Loading: true}
	svc := a.songLinks
	a.mu.Unlock()
	if svc == nil {
		svc = songlink.NewService()
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		links := svc.FetchArtistLinks(ctx, name)
		a.mu.Lock()
		defer a.mu.Unlock()
		if a.shareSeq != seq {
			return
		}
		a.share = ShareState{Kind: "artist", TargetID: artist.ID, Loading: false, Links: links}
	}()
}

// CopySongLink resolves the song's song.link universal URL and places it on
// the clipboard through Snapshot.ClipboardText. When no catalogue match is
// found it reports the same message as the official app.
func (a *App) CopySongLink(song subsonic.Song) {
	title := strings.TrimSpace(song.Title)
	if title == "" {
		a.SetNote("No link found for this song")
		return
	}
	a.mu.Lock()
	svc := a.songLinks
	a.mu.Unlock()
	if svc == nil {
		svc = songlink.NewService()
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		links := svc.FetchLinks(ctx, title, song.Artist)
		a.mu.Lock()
		defer a.mu.Unlock()
		if strings.TrimSpace(links.PageURL) == "" {
			a.setNoteLocked("No link found for this song")
			return
		}
		a.clipboardText = links.PageURL
		a.clipboardSeq++
		a.setNoteLocked("Link copied")
	}()
}

// SetClipboard publishes text for the UI layer to place on the system
// clipboard on its next frame.
func (a *App) SetClipboard(text string) {
	if text == "" {
		return
	}
	a.mu.Lock()
	a.clipboardText = text
	a.clipboardSeq++
	a.mu.Unlock()
}
