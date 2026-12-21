package appcore

import (
	"context"
	"crypto/sha1"
	"encoding/hex"
	"encoding/json"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

type lrclibItem struct {
	TrackName    string `json:"trackName"`
	ArtistName   string `json:"artistName"`
	PlainLyrics  string `json:"plainLyrics"`
	SyncedLyrics string `json:"syncedLyrics"`
	Instrumental bool   `json:"instrumental"`
}

type LyricsCache struct {
	PlainLyrics  string `json:"plain_lyrics"`
	SyncedLyrics string `json:"synced_lyrics"`
	Instrumental bool   `json:"instrumental"`
}

type LyricLine struct {
	Time float64
	Text string
}

type LyricsDocument struct {
	Lines        []LyricLine
	Timed        bool
	Instrumental bool
	Title        string
	Artist       string
}

var lrcMarkPattern = regexp.MustCompile(`\[([0-9]{1,3}):([0-9]{2})(?:[.:]([0-9]{1,3}))?\]`)
var lrcExtraPattern = regexp.MustCompile(`<[^>]*>`)
var lrclibHTTP = &http.Client{Timeout: 15 * time.Second}

func ParseLRCLines(raw string) []LyricLine {
	if strings.TrimSpace(raw) == "" {
		return nil
	}
	raw = strings.ReplaceAll(raw, "\r\n", "\n")
	var lines []LyricLine
	for _, row := range strings.Split(raw, "\n") {
		matches := lrcMarkPattern.FindAllStringSubmatchIndex(row, -1)
		if len(matches) == 0 {
			continue
		}
		text := strings.TrimSpace(lrcExtraPattern.ReplaceAllString(row[matches[len(matches)-1][1]:], ""))
		if text == "" {
			continue
		}
		for _, match := range matches {
			minStr := row[match[2]:match[3]]
			secStr := row[match[4]:match[5]]
			fracStr := ""
			if match[6] >= 0 && match[7] > match[6] {
				fracStr = row[match[6]:match[7]]
			}
			minutes, _ := strconv.Atoi(minStr)
			seconds, _ := strconv.Atoi(secStr)
			frac := 0.0
			if fracStr != "" {
				value, _ := strconv.Atoi(fracStr)
				switch len(fracStr) {
				case 1:
					frac = float64(value) / 10
				case 2:
					frac = float64(value) / 100
				default:
					frac = float64(value) / 1000
				}
			}
			lines = append(lines, LyricLine{
				Time: float64(minutes*60+seconds) + frac,
				Text: text,
			})
		}
	}
	sort.SliceStable(lines, func(i, j int) bool {
		return lines[i].Time < lines[j].Time
	})
	return lines
}

func PlainLyricLines(text string) []LyricLine {
	if strings.TrimSpace(text) == "" {
		return nil
	}
	text = strings.ReplaceAll(text, "\r\n", "\n")
	rows := strings.Split(text, "\n")
	lines := make([]LyricLine, 0, len(rows))
	lastBlank := false
	for _, row := range rows {
		trimmed := strings.TrimSpace(row)
		if trimmed == "" {
			if !lastBlank {
				lines = append(lines, LyricLine{Text: " "})
				lastBlank = true
			}
			continue
		}
		lastBlank = false
		lines = append(lines, LyricLine{Text: trimmed})
	}
	return lines
}

func BuildLyricsDocument(data LyricsCache, title, artist string) LyricsDocument {
	doc := LyricsDocument{Title: title, Artist: artist, Instrumental: data.Instrumental}
	if data.Instrumental && data.SyncedLyrics == "" && data.PlainLyrics == "" {
		doc.Lines = []LyricLine{{Text: "Instrumental"}}
		return doc
	}
	if timed := ParseLRCLines(data.SyncedLyrics); len(timed) > 0 {
		doc.Timed = true
		doc.Lines = timed
		return doc
	}
	if plain := PlainLyricLines(data.PlainLyrics); len(plain) > 0 {
		doc.Lines = plain
		return doc
	}
	if plain := PlainLyricLines(lrcMarkPattern.ReplaceAllString(data.SyncedLyrics, "")); len(plain) > 0 {
		doc.Lines = plain
	}
	return doc
}

func lyricsCachePath(paths config.Paths, song subsonic.Song) string {
	key := strings.ToLower(strings.TrimSpace(song.Title)) + "|" +
		strings.ToLower(strings.TrimSpace(song.Artist)) + "|" +
		strings.ToLower(strings.TrimSpace(song.Album)) + "|" + strconv.Itoa(song.Duration)
	sum := sha1.Sum([]byte(key))
	return filepath.Join(paths.CacheDir, "lyrics", hex.EncodeToString(sum[:16])+".json")
}

func writeLyricsCache(path string, data LyricsCache) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	encoded, err := json.Marshal(data)
	if err != nil {
		return err
	}
	return os.WriteFile(path, encoded, 0o600)
}

func lrclibGET(ctx context.Context, rawURL string) (int, []byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, rawURL, nil)
	if err != nil {
		return 0, nil, err
	}
	req.Header.Set("User-Agent", "Aura Crossplatform/0.1 (https://github.com/noanGit/aura-crossplatform)")
	req.Header.Set("Accept", "application/json")
	resp, err := lrclibHTTP.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer resp.Body.Close()
	data, err := io.ReadAll(io.LimitReader(resp.Body, 2<<20))
	if err != nil {
		return resp.StatusCode, nil, err
	}
	return resp.StatusCode, data, nil
}

func cacheFromItem(item lrclibItem) (LyricsCache, bool) {
	if item.SyncedLyrics != "" || item.PlainLyrics != "" || item.Instrumental {
		return LyricsCache{
			PlainLyrics:  item.PlainLyrics,
			SyncedLyrics: item.SyncedLyrics,
			Instrumental: item.Instrumental,
		}, true
	}
	return LyricsCache{}, false
}

func fetchLRCLIB(ctx context.Context, song subsonic.Song) (LyricsCache, bool) {
	if strings.TrimSpace(song.Title) == "" {
		return LyricsCache{}, false
	}
	query := url.Values{}
	query.Set("track_name", song.Title)
	if song.Artist != "" {
		query.Set("artist_name", song.Artist)
	}
	if song.Album != "" {
		query.Set("album_name", song.Album)
	}
	if song.Duration > 0 {
		query.Set("duration", strconv.Itoa(song.Duration))
	}
	status, body, err := lrclibGET(ctx, "https://lrclib.net/api/get?"+query.Encode())
	if err == nil && status == 200 {
		var item lrclibItem
		if json.Unmarshal(body, &item) == nil {
			if data, ok := cacheFromItem(item); ok {
				return data, true
			}
		}
	}

	search := url.Values{}
	search.Set("track_name", song.Title)
	if song.Artist != "" {
		search.Set("artist_name", song.Artist)
	}
	status, body, err = lrclibGET(ctx, "https://lrclib.net/api/search?"+search.Encode())
	if err != nil || status != 200 {
		return LyricsCache{}, false
	}
	var items []lrclibItem
	if json.Unmarshal(body, &items) != nil {
		return LyricsCache{}, false
	}
	for _, item := range items {
		if data, ok := cacheFromItem(item); ok {
			return data, true
		}
	}
	return LyricsCache{}, false
}

func lyricsTrackKey(song subsonic.Song) string {
	return strings.ToLower(strings.TrimSpace(song.Title)) + "|" +
		strings.ToLower(strings.TrimSpace(song.Artist)) + "|" +
		strings.ToLower(strings.TrimSpace(song.Album)) + "|" + strconv.Itoa(song.Duration)
}

func (a *App) SetLyricsActive(active bool) {
	a.mu.Lock()
	changed := active != a.lyricsActive
	a.lyricsActive = active
	if active && changed {
		a.loadLyricsForCurrentLocked()
	}
	a.mu.Unlock()
}

func (a *App) EnsureLyrics() {
	a.mu.Lock()
	a.lyricsActive = true
	a.loadLyricsForCurrentLocked()
	a.mu.Unlock()
}

// RefetchLyrics discards the cached sheet for the current song and asks for it
// again, matching the Reload / Try again actions of the official Mac client.
func (a *App) RefetchLyrics() {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.currentSong != nil {
		_ = os.Remove(lyricsCachePath(a.Paths, *a.currentSong))
	}
	a.lyricsSeq++
	a.lyricsDoc = LyricsDocument{}
	a.lyrics = LyricsState{}
	a.lyricsActiveIdx = 0
	a.lyricsActive = true
	a.loadLyricsForCurrentLocked()
}

func (a *App) applyLyricsDocumentLocked(doc LyricsDocument) {
	a.lyricsDoc = doc
	a.lyrics.Doc = doc
	a.lyrics.Message = ""
	a.lyrics.Loading = false
	a.lyrics.HasDoc = len(doc.Lines) > 0
	a.lyricsActiveIdx = 0
	if doc.Timed {
		a.updateLyricsTimeLocked(a.currentPositionMSLocked())
	}
}

func (a *App) updateLyricsTimeLocked(positionMS int64) {
	if !a.lyricsDoc.Timed || len(a.lyricsDoc.Lines) == 0 {
		return
	}
	offset := 0.0
	if a.Cfg != nil {
		offset = clampLyricsOffset(a.Cfg.View().LyricsOffset)
	}
	seconds := float64(positionMS)/1000 + offset
	active := 0
	for i, line := range a.lyricsDoc.Lines {
		if line.Time <= seconds+0.05 {
			active = i
		} else {
			break
		}
	}
	a.lyricsActiveIdx = active
	a.lyrics.Active = active
}

func (a *App) loadLyricsForCurrentLocked() {
	if a.currentSong == nil || strings.TrimSpace(a.currentSong.Title) == "" {
		a.lyricsSeq++
		a.lyricsDoc = LyricsDocument{}
		a.lyrics = LyricsState{Message: "Play a track to load lyrics."}
		a.lyricsActiveIdx = 0
		return
	}
	if strings.TrimSpace(a.currentSong.PreviewURL) != "" {
		a.lyricsSeq++
		a.lyricsDoc = LyricsDocument{}
		a.lyrics = LyricsState{TrackKey: lyricsTrackKey(*a.currentSong), Message: "No lyrics for this song."}
		a.lyricsActiveIdx = 0
		return
	}
	song := *a.currentSong
	trackKey := lyricsTrackKey(song)
	if a.lyrics.Loading && a.lyrics.TrackKey == trackKey {
		return
	}
	a.lyricsSeq++
	seq := a.lyricsSeq
	cachePath := lyricsCachePath(a.Paths, song)
	if raw, err := os.ReadFile(cachePath); err == nil {
		var data LyricsCache
		if json.Unmarshal(raw, &data) == nil {
			doc := BuildLyricsDocument(data, song.Title, song.Artist)
			if len(doc.Lines) > 0 {
				a.lyrics.TrackKey = trackKey
				a.applyLyricsDocumentLocked(doc)
				return
			}
		}
	}
	a.lyricsDoc = LyricsDocument{}
	a.lyrics = LyricsState{
		TrackKey: trackKey,
		Message:  "Loading lyrics...",
		Loading:  true,
	}
	a.lyricsActiveIdx = 0
	go func(songCopy subsonic.Song, seq uint64, cachePath, key string) {
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		data, ok := fetchLRCLIB(ctx, songCopy)
		a.mu.Lock()
		defer a.mu.Unlock()
		if seq != a.lyricsSeq {
			return
		}
		if !ok {
			a.lyricsDoc = LyricsDocument{}
			a.lyrics = LyricsState{TrackKey: key, Message: "No lyrics found."}
			a.lyricsActiveIdx = 0
			return
		}
		_ = writeLyricsCache(cachePath, data)
		a.lyrics.TrackKey = key
		a.applyLyricsDocumentLocked(BuildLyricsDocument(data, songCopy.Title, songCopy.Artist))
	}(song, seq, cachePath, trackKey)
}
