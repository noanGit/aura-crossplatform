package songlink

import (
	"context"
	"fmt"
	"net/url"
	"strings"
)

// FetchAlbumLinks resolves streaming destinations for an album. Unlike
// FetchLinks there is no song.link universal page for albums, so PageURL is
// left empty; Apple Music and Deezer use direct catalogue hits when available
// and Spotify/YouTube Music/Yandex remain honest search fallbacks.
func (s *Service) FetchAlbumLinks(ctx context.Context, album, artist string) SongLinks {
	if s == nil {
		return SongLinks{}
	}
	album = strings.TrimSpace(album)
	artist = strings.TrimSpace(artist)
	if album == "" {
		return SongLinks{}
	}
	key := "album|" + cacheKey(album, artist)
	if cached, ok := s.cached(key); ok {
		return cached
	}
	links := s.fetchAlbumLinks(ctx, album, artist)
	s.store(key, links)
	return links
}

// FetchArtistLinks resolves streaming destinations for an artist.
func (s *Service) FetchArtistLinks(ctx context.Context, artist string) SongLinks {
	if s == nil {
		return SongLinks{}
	}
	artist = strings.TrimSpace(artist)
	if artist == "" {
		return SongLinks{}
	}
	key := "artist|" + cacheKey(artist, "")
	if cached, ok := s.cached(key); ok {
		return cached
	}
	links := s.fetchArtistLinks(ctx, artist)
	s.store(key, links)
	return links
}

func (s *Service) cached(key string) (SongLinks, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	cached, ok := s.cache[key]
	if !ok {
		return SongLinks{}, false
	}
	return cloneLinks(cached), true
}

func (s *Service) store(key string, links SongLinks) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if len(s.cache) >= 64 {
		for k := range s.cache {
			delete(s.cache, k)
			if len(s.cache) < 48 {
				break
			}
		}
	}
	s.cache[key] = cloneLinks(links)
}

func searchFallbackLinks(title, artist string) SongLinks {
	return SongLinks{
		Spotify: &PlatformLink{
			URL:      spotifySearchURL(title, artist),
			IsSearch: true,
		},
		YouTubeMusic: &PlatformLink{
			URL:      youtubeMusicSearchURL(title, artist),
			IsSearch: true,
		},
		Yandex: &PlatformLink{
			URL:      yandexSearchURL(title, artist),
			IsSearch: true,
		},
	}
}

func (s *Service) fetchAlbumLinks(ctx context.Context, album, artist string) SongLinks {
	country := localeCountry()
	itunesCh := make(chan *catalogueMatch, 1)
	deezerCh := make(chan *catalogueMatch, 1)
	go func() { itunesCh <- s.searchITunesAlbum(ctx, album, artist, country) }()
	go func() { deezerCh <- s.searchDeezerAlbum(ctx, album, artist) }()
	itunes := <-itunesCh
	deezer := <-deezerCh

	links := searchFallbackLinks(album, artist)
	if itunes != nil {
		links.AppleMusic = &PlatformLink{URL: itunes.url}
	}
	if deezer != nil {
		links.Deezer = &PlatformLink{URL: deezer.url}
	}
	return links
}

func (s *Service) fetchArtistLinks(ctx context.Context, artist string) SongLinks {
	country := localeCountry()
	itunesCh := make(chan *catalogueMatch, 1)
	deezerCh := make(chan *catalogueMatch, 1)
	go func() { itunesCh <- s.searchITunesArtist(ctx, artist, country) }()
	go func() { deezerCh <- s.searchDeezerArtist(ctx, artist) }()
	itunes := <-itunesCh
	deezer := <-deezerCh

	links := searchFallbackLinks("", artist)
	if itunes != nil {
		links.AppleMusic = &PlatformLink{URL: itunes.url}
	}
	if deezer != nil {
		links.Deezer = &PlatformLink{URL: deezer.url}
	}
	return links
}

type itunesAlbumSearchResponse struct {
	ResultCount int           `json:"resultCount"`
	Results     []itunesAlbum `json:"results"`
}

type itunesAlbum struct {
	CollectionID      int64  `json:"collectionId"`
	CollectionName    string `json:"collectionName"`
	ArtistName        string `json:"artistName"`
	CollectionViewURL string `json:"collectionViewUrl"`
}

func (s *Service) searchITunesAlbum(ctx context.Context, album, artist, country string) *catalogueMatch {
	searchQuery := strings.TrimSpace(PrimaryArtist(artist) + " " + CleanTitle(album))
	u, err := url.Parse(s.itunesBase + "/search")
	if err != nil {
		return nil
	}
	q := u.Query()
	q.Set("term", searchQuery)
	q.Set("media", "music")
	q.Set("entity", "album")
	q.Set("country", country)
	q.Set("limit", "10")
	u.RawQuery = q.Encode()

	var decoded itunesAlbumSearchResponse
	if _, err := s.getJSON(ctx, u.String(), &decoded); err != nil {
		return nil
	}
	target := CleanTitle(album)
	var best *itunesAlbum
	bestScore := 0
	for i := range decoded.Results {
		item := &decoded.Results[i]
		if albumArtist := artist; albumArtist != "" && !ArtistMatches(item.ArtistName, albumArtist) {
			continue
		}
		score := TitleScore(item.CollectionName, target)
		if score <= 0 {
			continue
		}
		if best == nil || score > bestScore ||
			(score == bestScore && !IsExactArtist(best.ArtistName, artist) && IsExactArtist(item.ArtistName, artist)) {
			best = item
			bestScore = score
		}
	}
	if best == nil || best.CollectionID == 0 || best.CollectionViewURL == "" {
		return nil
	}
	return &catalogueMatch{url: CleanStoreURL(best.CollectionViewURL), trackID: best.CollectionID}
}

func (s *Service) searchDeezerAlbum(ctx context.Context, album, artist string) *catalogueMatch {
	safeArtist := strings.ReplaceAll(PrimaryArtist(artist), `"`, `\"`)
	safeAlbum := strings.ReplaceAll(CleanTitle(album), `"`, `\"`)
	u, err := url.Parse(s.deezerBase + "/search/album")
	if err != nil {
		return nil
	}
	q := u.Query()
	q.Set("q", strings.TrimSpace(func() string {
		if artist == "" {
			return fmt.Sprintf(`album:"%s"`, safeAlbum)
		}
		return fmt.Sprintf(`artist:"%s" album:"%s"`, safeArtist, safeAlbum)
	}()))
	q.Set("limit", "5")
	u.RawQuery = q.Encode()

	var decoded deezerSearchResponse
	if _, err := s.getJSON(ctx, u.String(), &decoded); err != nil {
		return nil
	}
	target := CleanTitle(album)
	var best *deezerTrack
	bestScore := 0
	for i := range decoded.Data {
		item := &decoded.Data[i]
		artistName := bestArtistName(item)
		if artist != "" && !ArtistMatches(artistName, artist) {
			continue
		}
		score := TitleScore(item.Title, target)
		if score <= 0 {
			continue
		}
		if best == nil || score > bestScore ||
			(score == bestScore && !IsExactArtist(bestArtistName(best), artist) && IsExactArtist(artistName, artist)) {
			best = item
			bestScore = score
		}
	}
	if best == nil || best.ID == 0 || best.Link == "" {
		return nil
	}
	return &catalogueMatch{url: best.Link, trackID: best.ID}
}

type itunesArtistSearchResponse struct {
	ResultCount int            `json:"resultCount"`
	Results     []itunesArtist `json:"results"`
}

type itunesArtist struct {
	ArtistName    string `json:"artistName"`
	ArtistLinkURL string `json:"artistLinkUrl"`
}

func (s *Service) searchITunesArtist(ctx context.Context, artist, country string) *catalogueMatch {
	u, err := url.Parse(s.itunesBase + "/search")
	if err != nil {
		return nil
	}
	q := u.Query()
	q.Set("term", artist)
	q.Set("media", "music")
	q.Set("entity", "musicArtist")
	q.Set("country", country)
	q.Set("limit", "5")
	u.RawQuery = q.Encode()

	var decoded itunesArtistSearchResponse
	if _, err := s.getJSON(ctx, u.String(), &decoded); err != nil {
		return nil
	}
	for i := range decoded.Results {
		item := &decoded.Results[i]
		if item.ArtistLinkURL == "" || !IsExactArtist(item.ArtistName, artist) {
			continue
		}
		return &catalogueMatch{url: CleanStoreURL(item.ArtistLinkURL)}
	}
	return nil
}

type deezerArtistSearchResponse struct {
	Data []deezerArtistResult `json:"data"`
}

type deezerArtistResult struct {
	ID   int64  `json:"id"`
	Name string `json:"name"`
	Link string `json:"link"`
}

func (s *Service) searchDeezerArtist(ctx context.Context, artist string) *catalogueMatch {
	u, err := url.Parse(s.deezerBase + "/search/artist")
	if err != nil {
		return nil
	}
	q := u.Query()
	q.Set("q", artist)
	q.Set("limit", "5")
	u.RawQuery = q.Encode()

	var decoded deezerArtistSearchResponse
	if _, err := s.getJSON(ctx, u.String(), &decoded); err != nil {
		return nil
	}
	for i := range decoded.Data {
		item := &decoded.Data[i]
		if item.ID == 0 || item.Link == "" {
			continue
		}
		if Fold(item.Name) == Fold(artist) {
			return &catalogueMatch{url: item.Link, trackID: item.ID}
		}
	}
	return nil
}
