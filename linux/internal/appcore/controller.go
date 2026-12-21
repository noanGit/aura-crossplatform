package appcore

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"path/filepath"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/secrets"
	"github.com/noanGit/aura-crossplatform/linux/internal/subsonic"
)

// Controller owns config/secrets and the active Subsonic client.
// It is embedded into App and kept free of any UI toolkit imports.
type Controller struct {
	Paths   config.Paths
	Cfg     *config.Store
	Secrets *secrets.FileStore

	client *subsonic.Client
	server subsonic.Server
}

func newController(paths config.Paths) (*Controller, error) {
	cfg, err := config.Open(paths)
	if err != nil {
		return nil, err
	}
	sec, err := secrets.OpenFile(paths.SecretsFile)
	if err != nil {
		return nil, err
	}
	return &Controller{Paths: paths, Cfg: cfg, Secrets: sec}, nil
}

func generateID() string {
	b := make([]byte, 8)
	_, _ = rand.Read(b)
	return hex.EncodeToString(b)
}

func (c *Controller) Restore() (bool, error) {
	srv, ok := c.Cfg.CurrentServer()
	if !ok || strings.TrimSpace(srv.URL) == "" {
		return false, nil
	}
	secret := c.Secrets.Get(srv.ID)
	srv.Password = secret.Password
	srv.APIKey = secret.APIKey
	srv.Headers = secret.Headers
	c.applyServer(srv)
	return true, nil
}

func (c *Controller) applyServer(srv subsonic.Server) {
	c.server = srv
	c.client = subsonic.NewClient(srv)
	c.applyClientOptions(c.client)
}

func (c *Controller) applyClientOptions(client *subsonic.Client) {
	if client == nil {
		return
	}
	var cfg config.Config
	if c.Cfg != nil {
		cfg = c.Cfg.View()
	} else {
		cfg = config.Default()
	}
	if cfg.CacheEnabled && c.Paths.CacheDir != "" {
		client.SetCache(filepath.Join(c.Paths.CacheDir, "api"), 20*time.Minute)
		client.SetCacheMaxBytes(int64(normalizeCacheMaxSizeMB(cfg.CacheMaxSizeMB)) * 1024 * 1024)
	} else {
		client.SetCache("", 0)
		client.SetCacheMaxBytes(0)
	}
	client.SetMusicFolders(cfg.SelectedMusicFolderIDs)
}

func (c *Controller) Client() *subsonic.Client { return c.client }
func (c *Controller) Server() subsonic.Server  { return c.server }

func (c *Controller) SaveServer(ctx context.Context, id, friendly, rawURL, username, password string) (subsonic.Server, error) {
	rawURL = strings.TrimSpace(rawURL)
	username = strings.TrimSpace(username)
	friendly = strings.TrimSpace(friendly)
	if rawURL == "" {
		return subsonic.Server{}, errors.New("server URL is required")
	}
	if username == "" {
		return subsonic.Server{}, errors.New("username is required")
	}
	if !strings.HasPrefix(rawURL, "http://") && !strings.HasPrefix(rawURL, "https://") {
		return subsonic.Server{}, errors.New("server URL must start with http:// or https://")
	}
	snapshot := c.Cfg.View()
	var srv subsonic.Server
	found := false
	if id != "" {
		for _, existing := range snapshot.Servers {
			if existing.ID == id {
				srv = existing
				found = true
				break
			}
		}
	}
	if !found {
		for _, existing := range snapshot.Servers {
			if existing.URL == rawURL && existing.Username == username {
				srv = existing
				found = true
				break
			}
		}
	}
	if !found {
		srv = subsonic.Server{ID: generateID()}
	}
	secret := c.Secrets.Get(srv.ID)
	srv.URL = rawURL
	srv.Username = username
	if friendly == "" {
		friendly = "Server"
	}
	srv.FriendlyName = friendly
	srv.Password = password
	srv.Headers = secret.Headers
	client := subsonic.NewClient(srv)
	if _, err := client.Ping(ctx); err != nil {
		return subsonic.Server{}, err
	}
	if err := c.Secrets.Set(srv.ID, secrets.Secret{Password: password, Headers: secret.Headers}); err != nil {
		return subsonic.Server{}, err
	}
	err := c.Cfg.Update(func(cfg *config.Config) {
		replaced := false
		for i := range cfg.Servers {
			if cfg.Servers[i].ID == srv.ID {
				cfg.Servers[i] = srv
				replaced = true
				break
			}
		}
		if !replaced {
			cfg.Servers = append(cfg.Servers, srv)
		}
		cfg.CurrentServer = srv.ID
	})
	if err != nil {
		return subsonic.Server{}, err
	}
	c.applyServer(srv)
	return srv, nil
}

func (c *Controller) ActivateServer(id string) (subsonic.Server, error) {
	snapshot := c.Cfg.View()
	var srv subsonic.Server
	found := false
	for _, existing := range snapshot.Servers {
		if existing.ID == id {
			srv = existing
			found = true
			break
		}
	}
	if !found {
		return subsonic.Server{}, errors.New("server not found")
	}
	secret := c.Secrets.Get(srv.ID)
	srv.Password = secret.Password
	srv.APIKey = secret.APIKey
	srv.Headers = secret.Headers
	if err := c.Cfg.Update(func(cfg *config.Config) {
		cfg.CurrentServer = srv.ID
	}); err != nil {
		return subsonic.Server{}, err
	}
	c.applyServer(srv)
	return srv, nil
}

func (c *Controller) Connect(ctx context.Context, rawURL, username, password string, headers map[string]string) (subsonic.Server, error) {
	rawURL = strings.TrimSpace(rawURL)
	username = strings.TrimSpace(username)
	if rawURL == "" {
		return subsonic.Server{}, errors.New("server URL is required")
	}
	if username == "" {
		return subsonic.Server{}, errors.New("username is required")
	}
	if !strings.HasPrefix(rawURL, "http://") && !strings.HasPrefix(rawURL, "https://") {
		return subsonic.Server{}, errors.New("server URL must start with http:// or https://")
	}
	snapshot := c.Cfg.View()
	var srv subsonic.Server
	found := false
	for _, existing := range snapshot.Servers {
		if existing.URL == rawURL && existing.Username == username {
			srv = existing
			found = true
			break
		}
	}
	if !found {
		srv = subsonic.Server{ID: generateID(), FriendlyName: "Server", URL: rawURL, Username: username}
	}
	srv.URL = rawURL
	srv.Username = username
	srv.Password = password
	srv.Headers = headers
	client := subsonic.NewClient(srv)
	if _, err := client.Ping(ctx); err != nil {
		return subsonic.Server{}, err
	}
	if err := c.Secrets.Set(srv.ID, secrets.Secret{Password: password, Headers: headers}); err != nil {
		return subsonic.Server{}, err
	}
	err := c.Cfg.Update(func(cfg *config.Config) {
		replaced := false
		for i := range cfg.Servers {
			if cfg.Servers[i].ID == srv.ID {
				cfg.Servers[i] = srv
				replaced = true
				break
			}
		}
		if !replaced {
			cfg.Servers = append(cfg.Servers, srv)
		}
		cfg.CurrentServer = srv.ID
	})
	if err != nil {
		return subsonic.Server{}, err
	}
	c.applyServer(srv)
	return srv, nil
}
