package subsonic

import (
	"context"
	"crypto/md5"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
)

const apiVersion = "1.16.1"

type ResponseInfo struct {
	Status       string
	Version      string
	OpenSubsonic bool
}

type Client struct {
	server   Server
	http     *http.Client
	name     string
	useLocal bool

	cacheDir      string
	cacheTTL      time.Duration
	cacheMaxBytes int64
	musicFolders  []int

	throttleMu    sync.Mutex
	nextAllowed   time.Time
	cooldownUntil time.Time
	minInterval   time.Duration
	sem           chan struct{}

	inflightMu sync.Mutex
	inflight   map[string]*inflightCall

	pruneMu   sync.Mutex
	lastPrune time.Time
}

type inflightCall struct {
	done chan struct{}
}

type apiHTTPError struct {
	Code int
	Body string
}

func (e *apiHTTPError) Error() string {
	return fmt.Sprintf("subsonic: HTTP %d: %s", e.Code, e.Body)
}

func NewClient(server Server) *Client {
	name := "Aura Crossplatform"
	return &Client{
		server:      server,
		http:        &http.Client{Timeout: 30 * time.Second},
		name:        name,
		cacheTTL:    20 * time.Minute,
		minInterval: 120 * time.Millisecond,
		sem:         make(chan struct{}, 4),
		inflight:    map[string]*inflightCall{},
	}
}

func (c *Client) SetUseLocal(useLocal bool) {
	c.useLocal = useLocal
}

func (c *Client) SetCache(dir string, ttl time.Duration) {
	c.cacheDir = dir
	if ttl > 0 {
		c.cacheTTL = ttl
	}
}

func (c *Client) SetMusicFolders(ids []int) {
	if len(ids) == 0 {
		c.musicFolders = nil
		return
	}
	c.musicFolders = append([]int(nil), ids...)
}

func (c *Client) Server() Server {
	return c.server
}

func musicFolderScopedEndpoint(endpoint string) bool {
	switch endpoint {
	case "getAlbumList2", "getArtists", "getArtist", "getStarred2", "search3", "getRandomSongs":
		return true
	}
	return false
}

func (c *Client) buildURL(endpoint string, params url.Values) (string, error) {
	base := c.server.BaseURL(c.useLocal)
	if base == "" {
		return "", errors.New("subsonic: empty server URL")
	}
	u, err := url.Parse(base + "/rest/" + endpoint)
	if err != nil {
		return "", fmt.Errorf("subsonic: invalid URL: %w", err)
	}
	q := u.Query()
	if c.server.APIKey != "" {
		q.Set("apiKey", c.server.APIKey)
	} else {
		salt := randomHex(8)
		sum := md5.Sum([]byte(c.server.Password + salt))
		q.Set("u", c.server.Username)
		q.Set("t", hex.EncodeToString(sum[:]))
		q.Set("s", salt)
	}
	q.Set("v", apiVersion)
	q.Set("c", c.name)
	q.Set("f", "json")
	keys := make([]string, 0, len(params))
	for k := range params {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	for _, k := range keys {
		for _, v := range params[k] {
			q.Add(k, v)
		}
	}
	if musicFolderScopedEndpoint(endpoint) && len(c.musicFolders) > 0 && (params == nil || !params.Has("musicFolderId")) {
		for _, id := range c.musicFolders {
			q.Add("musicFolderId", strconv.Itoa(id))
		}
	}
	u.RawQuery = q.Encode()
	return u.String(), nil
}

func randomHex(n int) string {
	b := make([]byte, (n+1)/2)
	if _, err := rand.Read(b); err != nil {
		return strings.Repeat("0", n)
	}
	return hex.EncodeToString(b)[:n]
}

func (c *Client) waitThrottle(ctx context.Context) error {
	if c.minInterval <= 0 {
		return nil
	}
	c.throttleMu.Lock()
	now := time.Now()
	start := now
	if c.nextAllowed.After(start) {
		start = c.nextAllowed
	}
	if c.cooldownUntil.After(start) {
		start = c.cooldownUntil
	}
	wait := start.Sub(now)
	c.nextAllowed = start.Add(c.minInterval)
	c.throttleMu.Unlock()
	if wait <= 0 {
		return nil
	}
	timer := time.NewTimer(wait)
	defer timer.Stop()
	select {
	case <-ctx.Done():
		return ctx.Err()
	case <-timer.C:
		return nil
	}
}

func (c *Client) setCooldown(delay time.Duration) {
	if delay <= 0 {
		return
	}
	c.throttleMu.Lock()
	until := time.Now().Add(delay)
	if until.After(c.cooldownUntil) {
		c.cooldownUntil = until
	}
	c.throttleMu.Unlock()
}

func (c *Client) acquireSlot(ctx context.Context) error {
	if c.sem == nil {
		return nil
	}
	select {
	case c.sem <- struct{}{}:
		return nil
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (c *Client) releaseSlot() {
	if c.sem != nil {
		<-c.sem
	}
}

func (c *Client) fetch(ctx context.Context, rawURL string) (int, http.Header, []byte, error) {
	if err := c.acquireSlot(ctx); err != nil {
		return 0, nil, nil, err
	}
	defer c.releaseSlot()
	if err := c.waitThrottle(ctx); err != nil {
		return 0, nil, nil, err
	}
	return c.request(ctx, rawURL)
}

func (c *Client) request(ctx context.Context, rawURL string) (int, http.Header, []byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, rawURL, nil)
	if err != nil {
		return 0, nil, nil, err
	}
	for k, v := range c.server.Headers {
		req.Header.Set(k, v)
	}
	resp, err := c.http.Do(req)
	if err != nil {
		return 0, nil, nil, err
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, 64<<20))
	if err != nil {
		return 0, nil, nil, err
	}
	return resp.StatusCode, resp.Header.Clone(), body, nil
}

func retryDelay(header http.Header) time.Duration {
	delay := 650 * time.Millisecond
	if value := strings.TrimSpace(header.Get("Retry-After")); value != "" {
		if seconds, err := strconv.Atoi(value); err == nil && seconds >= 0 {
			delay = time.Duration(seconds) * time.Second
		} else if when, err := http.ParseTime(value); err == nil {
			delay = time.Until(when)
		}
	}
	if delay < 100*time.Millisecond {
		delay = 100 * time.Millisecond
	}
	if delay > 3*time.Second {
		delay = 3 * time.Second
	}
	return delay
}

func trimBody(body []byte) string {
	msg := strings.TrimSpace(string(body))
	if len(msg) > 200 {
		msg = msg[:200]
	}
	return msg
}

func parseEnvelope(body []byte) (ResponseInfo, json.RawMessage, error) {
	var env struct {
		Response json.RawMessage `json:"subsonic-response"`
	}
	if err := json.Unmarshal(body, &env); err != nil {
		return ResponseInfo{}, nil, fmt.Errorf("subsonic: decode envelope: %w", err)
	}
	if len(env.Response) == 0 {
		return ResponseInfo{}, nil, errors.New("subsonic: empty response")
	}
	var meta struct {
		Status       string         `json:"status"`
		Version      string         `json:"version"`
		OpenSubsonic bool           `json:"openSubsonic"`
		Error        *SubsonicError `json:"error"`
	}
	if err := json.Unmarshal(env.Response, &meta); err != nil {
		return ResponseInfo{}, nil, fmt.Errorf("subsonic: decode response: %w", err)
	}
	info := ResponseInfo{Status: meta.Status, Version: meta.Version, OpenSubsonic: meta.OpenSubsonic}
	if meta.Status != "ok" {
		if meta.Error != nil {
			return info, env.Response, meta.Error
		}
		return info, env.Response, errors.New("subsonic: request failed")
	}
	return info, env.Response, nil
}

func (c *Client) do(ctx context.Context, endpoint string, params url.Values, key string, out any) (ResponseInfo, error) {
	var cachePath string
	if cacheableEndpoint(endpoint) {
		cachePath = c.cacheKeyPath(endpoint, params)
	}
	var stale *diskCacheEntry
	if cachePath != "" {
		if entry, ok := readDiskCache(cachePath); ok {
			if c.cacheTTL > 0 && time.Since(entry.FetchedAt) < c.cacheTTL {
				return entry.decode(key, out)
			}
			stale = &entry
		}
	}
	qURL, err := c.buildURL(endpoint, params)
	if err != nil {
		return ResponseInfo{}, err
	}
	if cachePath != "" {
		c.inflightMu.Lock()
		if call, ok := c.inflight[cachePath]; ok {
			c.inflightMu.Unlock()
			select {
			case <-call.done:
			case <-ctx.Done():
				return ResponseInfo{}, ctx.Err()
			}
			if entry, ok := readDiskCache(cachePath); ok {
				return entry.decode(key, out)
			}
			if stale != nil {
				return stale.decode(key, out)
			}
			return ResponseInfo{}, errors.New("subsonic: request failed")
		}
		call := &inflightCall{done: make(chan struct{})}
		c.inflight[cachePath] = call
		c.inflightMu.Unlock()
		defer func() {
			c.inflightMu.Lock()
			delete(c.inflight, cachePath)
			c.inflightMu.Unlock()
			close(call.done)
		}()
	}
	var lastErr error
	for attempt := 0; attempt < 2; attempt++ {
		status, header, body, err := c.fetch(ctx, qURL)
		if err != nil {
			if stale != nil && ctx.Err() == nil {
				if info, decodeErr := stale.decode(key, out); decodeErr == nil {
					return info, nil
				}
			}
			return ResponseInfo{}, err
		}
		if status < 200 || status >= 300 {
			apiErr := &apiHTTPError{Code: status, Body: trimBody(body)}
			if status == http.StatusTooManyRequests {
				c.setCooldown(retryDelay(header))
			} else if status >= 500 {
				c.setCooldown(400 * time.Millisecond)
			}
			if stale != nil && (status == http.StatusTooManyRequests || status >= 500) {
				if info, decodeErr := stale.decode(key, out); decodeErr == nil {
					return info, nil
				}
			}
			lastErr = apiErr
			if status == http.StatusTooManyRequests && attempt == 0 {
				continue
			}
			return ResponseInfo{}, apiErr
		}
		info, raw, parseErr := parseEnvelope(body)
		if parseErr != nil {
			return ResponseInfo{}, parseErr
		}
		if err := decodeKey(raw, key, out); err != nil {
			return info, err
		}
		if cachePath != "" {
			if err := writeDiskCache(cachePath, diskCacheEntry{
				FetchedAt:    time.Now(),
				Status:       info.Status,
				Version:      info.Version,
				OpenSubsonic: info.OpenSubsonic,
				Response:     raw,
			}); err == nil {
				c.pruneDiskCache(cachePath)
			}
		}
		return info, nil
	}
	if lastErr != nil {
		return ResponseInfo{}, lastErr
	}
	return ResponseInfo{}, errors.New("subsonic: request failed")
}
