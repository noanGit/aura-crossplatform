package subsonic

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"time"
)

type diskCacheEntry struct {
	FetchedAt    time.Time       `json:"fetched_at"`
	Status       string          `json:"status"`
	Version      string          `json:"version"`
	OpenSubsonic bool            `json:"open_subsonic"`
	Response     json.RawMessage `json:"response"`
}

func cacheableEndpoint(endpoint string) bool {
	switch endpoint {
	case "getAlbumList2", "getAlbum", "getArtists", "getArtist",
		"getPlaylists", "getPlaylist", "search3", "getStarred2",
		"getRandomSongs", "getSimilarSongs2", "getGenres":
		return true
	}
	return false
}

func (c *Client) cacheKeyPath(endpoint string, params url.Values) string {
	if c.cacheDir == "" {
		return ""
	}
	key := c.server.BaseURL(c.useLocal) + "\x00" + c.server.Username + "\x00" + endpoint + "\x00" + params.Encode()
	sum := sha256.Sum256([]byte(key))
	return filepath.Join(c.cacheDir, hex.EncodeToString(sum[:])+".json")
}

func readDiskCache(path string) (diskCacheEntry, bool) {
	data, err := os.ReadFile(path)
	if err != nil {
		return diskCacheEntry{}, false
	}
	var entry diskCacheEntry
	if err := json.Unmarshal(data, &entry); err != nil || len(entry.Response) == 0 {
		return diskCacheEntry{}, false
	}
	return entry, true
}

func writeDiskCache(path string, entry diskCacheEntry) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	data, err := json.Marshal(entry)
	if err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".cache-*")
	if err != nil {
		return err
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)
	if err := tmp.Chmod(0o600); err != nil {
		tmp.Close()
		return err
	}
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmpName, path)
}

func (e diskCacheEntry) decode(key string, out any) (ResponseInfo, error) {
	info := ResponseInfo{Status: e.Status, Version: e.Version, OpenSubsonic: e.OpenSubsonic}
	if err := decodeKey(e.Response, key, out); err != nil {
		return info, err
	}
	return info, nil
}

func (c *Client) invalidateCache() {
	if c.cacheDir == "" {
		return
	}
	entries, err := os.ReadDir(c.cacheDir)
	if err != nil {
		return
	}
	for _, entry := range entries {
		if entry.IsDir() || filepath.Ext(entry.Name()) != ".json" {
			continue
		}
		_ = os.Remove(filepath.Join(c.cacheDir, entry.Name()))
	}
}

func decodeKey(raw json.RawMessage, key string, out any) error {
	if out == nil || key == "" {
		return nil
	}
	// Stream through the top-level object instead of materialising a
	// map[string]json.RawMessage for every response.
	dec := json.NewDecoder(bytes.NewReader(raw))
	tok, err := dec.Token()
	if err != nil {
		return err
	}
	if delim, ok := tok.(json.Delim); !ok || delim != '{' {
		return fmt.Errorf("subsonic: decode %s: expected object", key)
	}
	for dec.More() {
		tok, err := dec.Token()
		if err != nil {
			return err
		}
		name, _ := tok.(string)
		if name == key {
			var value json.RawMessage
			if err := dec.Decode(&value); err != nil {
				return err
			}
			if bytes.Equal(bytes.TrimSpace(value), []byte("null")) {
				return nil
			}
			if err := json.Unmarshal(value, out); err != nil {
				return fmt.Errorf("subsonic: decode %s: %w", key, err)
			}
			return nil
		}
		var skip json.RawMessage
		if err := dec.Decode(&skip); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) ClearCache() {
	c.invalidateCache()
}

func (c *Client) SetCacheMaxBytes(maxBytes int64) {
	c.cacheMaxBytes = maxBytes
}

func (c *Client) pruneDiskCache(keepPath string) {
	if c.cacheDir == "" || c.cacheMaxBytes <= 0 {
		return
	}
	// Full directory scans are expensive for realistic cache limits; debounce
	// them while keeping small test/emergency limits immediate.
	if c.cacheMaxBytes > 1<<20 {
		c.pruneMu.Lock()
		if !c.lastPrune.IsZero() && time.Since(c.lastPrune) < 10*time.Second {
			c.pruneMu.Unlock()
			return
		}
		c.lastPrune = time.Now()
		c.pruneMu.Unlock()
	}
	entries, err := os.ReadDir(c.cacheDir)
	if err != nil {
		return
	}
	type cacheFile struct {
		path    string
		size    int64
		modTime time.Time
	}
	files := make([]cacheFile, 0, len(entries))
	var total int64
	for _, entry := range entries {
		if entry.IsDir() || filepath.Ext(entry.Name()) != ".json" {
			continue
		}
		info, err := entry.Info()
		if err != nil {
			continue
		}
		path := filepath.Join(c.cacheDir, entry.Name())
		files = append(files, cacheFile{path: path, size: info.Size(), modTime: info.ModTime()})
		total += info.Size()
	}
	if total <= c.cacheMaxBytes {
		return
	}
	sort.Slice(files, func(i, j int) bool {
		if !files[i].modTime.Equal(files[j].modTime) {
			return files[i].modTime.Before(files[j].modTime)
		}
		return files[i].path < files[j].path
	})
	keep := filepath.Clean(keepPath)
	for _, file := range files {
		if total <= c.cacheMaxBytes {
			break
		}
		if filepath.Clean(file.path) == keep {
			continue
		}
		if err := os.Remove(file.path); err == nil {
			total -= file.size
		}
	}
}
