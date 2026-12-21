package appcore

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/url"
	"os/exec"
	"runtime"
	"strconv"
	"strings"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/config"
	"github.com/noanGit/aura-crossplatform/linux/internal/secrets"
)

var (
	lastfmHTTPClient       = &http.Client{Timeout: 12 * time.Second}
	geminiHTTPClient       = &http.Client{Timeout: 15 * time.Second}
	lyricsServerHTTPClient = &http.Client{Timeout: 15 * time.Second}
)

type lastfmUserInfoResponse struct {
	Error   int    `json:"error"`
	Message string `json:"message"`
	User    struct {
		Name      string          `json:"name"`
		Playcount json.RawMessage `json:"playcount"`
	} `json:"user"`
}

func parseLastfmPlaycount(raw json.RawMessage) int64 {
	trimmed := strings.TrimSpace(string(raw))
	if trimmed == "" || trimmed == "null" {
		return 0
	}
	var text string
	if err := json.Unmarshal(raw, &text); err == nil {
		n, _ := strconv.ParseInt(strings.TrimSpace(text), 10, 64)
		return n
	}
	var n int64
	if err := json.Unmarshal(raw, &n); err == nil {
		return n
	}
	var f float64
	if err := json.Unmarshal(raw, &f); err == nil {
		return int64(f)
	}
	return 0
}

func (a *App) failLastfm(seq uint64, message string) {
	a.mu.Lock()
	if seq != a.lastfmSeq {
		a.mu.Unlock()
		return
	}
	a.lastfmConnecting = false
	a.lastfmError = message
	a.setNoteLocked(message)
	a.mu.Unlock()
}

func (a *App) ConnectLastfm(username, apiKey string) {
	username = strings.TrimSpace(username)
	apiKey = strings.TrimSpace(apiKey)
	if username == "" {
		a.mu.Lock()
		a.lastfmError = "Username is required."
		a.setNoteLocked(a.lastfmError)
		a.mu.Unlock()
		return
	}
	if apiKey == "" {
		apiKey = strings.TrimSpace(a.Secrets.Get(secrets.GlobalKey).LastfmAPIKey)
		if apiKey == "" {
			a.mu.Lock()
			a.lastfmError = "API key is required"
			a.setNoteLocked(a.lastfmError)
			a.mu.Unlock()
			return
		}
	}
	a.mu.Lock()
	a.lastfmSeq++
	seq := a.lastfmSeq
	a.lastfmConnecting = true
	a.lastfmError = ""
	a.mu.Unlock()

	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
		defer cancel()
		endpoint := "https://ws.audioscrobbler.com/2.0/?method=user.getinfo&user=" +
			url.QueryEscape(username) + "&api_key=" + url.QueryEscape(apiKey) + "&format=json"
		req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
		if err != nil {
			a.failLastfm(seq, err.Error())
			return
		}
		resp, err := lastfmHTTPClient.Do(req)
		if err != nil {
			a.failLastfm(seq, err.Error())
			return
		}
		defer resp.Body.Close()
		body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
		if err != nil {
			a.failLastfm(seq, err.Error())
			return
		}
		var parsed lastfmUserInfoResponse
		unmarshalErr := json.Unmarshal(body, &parsed)
		if resp.StatusCode >= 400 {
			message := ""
			if unmarshalErr == nil {
				message = strings.TrimSpace(parsed.Message)
			}
			if message == "" {
				message = "HTTP " + strconv.Itoa(resp.StatusCode)
			}
			a.failLastfm(seq, message)
			return
		}
		if unmarshalErr != nil {
			a.failLastfm(seq, "invalid response from Last.fm")
			return
		}
		if parsed.Error != 0 {
			message := strings.TrimSpace(parsed.Message)
			if message == "" {
				message = "Last.fm error " + strconv.Itoa(parsed.Error)
			}
			a.failLastfm(seq, message)
			return
		}
		account := strings.TrimSpace(parsed.User.Name)
		if account == "" {
			account = username
		}
		scrobbles := parseLastfmPlaycount(parsed.User.Playcount)

		if err := a.Cfg.Update(func(c *config.Config) { c.LastfmUsername = account }); err != nil {
			a.failLastfm(seq, err.Error())
			return
		}
		secret := a.Secrets.Get(secrets.GlobalKey)
		secret.LastfmAPIKey = apiKey
		if err := a.Secrets.Set(secrets.GlobalKey, secret); err != nil {
			a.failLastfm(seq, err.Error())
			return
		}

		a.mu.Lock()
		if seq != a.lastfmSeq {
			a.mu.Unlock()
			return
		}
		a.lastfmScrobbles = int(scrobbles)
		a.lastfmConnecting = false
		a.lastfmError = ""
		a.setNoteLocked("Last.fm connected.")
		a.mu.Unlock()
	}()
}

func (a *App) DisconnectLastfm() {
	a.mu.Lock()
	a.lastfmSeq++
	a.lastfmConnecting = false
	a.lastfmError = ""
	a.lastfmScrobbles = 0
	a.mu.Unlock()
	_ = a.Cfg.Update(func(c *config.Config) { c.LastfmUsername = "" })
	secret := a.Secrets.Get(secrets.GlobalKey)
	secret.LastfmAPIKey = ""
	_ = a.Secrets.Set(secrets.GlobalKey, secret)
	a.mu.Lock()
	a.setNoteLocked("Last.fm disconnected.")
	a.mu.Unlock()
}

type geminiErrorResponse struct {
	Error struct {
		Message string `json:"message"`
		Status  string `json:"status"`
	} `json:"error"`
}

func (a *App) failGemini(seq uint64, message string) {
	a.mu.Lock()
	if seq != a.geminiSeq {
		a.mu.Unlock()
		return
	}
	a.geminiChecking = false
	a.geminiCheckOK = false
	a.geminiCheckError = message
	a.setNoteLocked(message)
	a.mu.Unlock()
}

func (a *App) SetGeminiKey(key string) {
	key = strings.TrimSpace(key)
	secret := a.Secrets.Get(secrets.GlobalKey)
	secret.GeminiAPIKey = key
	err := a.Secrets.Set(secrets.GlobalKey, secret)
	a.mu.Lock()
	a.geminiSeq++
	a.geminiChecking = false
	a.geminiCheckOK = false
	a.geminiCheckError = ""
	if err != nil {
		a.setNoteLocked("Could not save Gemini API key: " + err.Error())
	} else if key == "" {
		a.setNoteLocked("Gemini API key removed.")
	} else {
		a.setNoteLocked("Gemini API key saved.")
	}
	a.mu.Unlock()
}

func (a *App) RemoveGeminiKey() {
	secret := a.Secrets.Get(secrets.GlobalKey)
	secret.GeminiAPIKey = ""
	err := a.Secrets.Set(secrets.GlobalKey, secret)
	a.mu.Lock()
	a.geminiSeq++
	a.geminiChecking = false
	a.geminiCheckOK = false
	a.geminiCheckError = ""
	if err != nil {
		a.setNoteLocked("Could not remove Gemini API key: " + err.Error())
	} else {
		a.setNoteLocked("Gemini API key removed.")
	}
	a.mu.Unlock()
}

func (a *App) CheckGeminiKey() {
	key := strings.TrimSpace(a.Secrets.Get(secrets.GlobalKey).GeminiAPIKey)
	a.mu.Lock()
	a.geminiSeq++
	seq := a.geminiSeq
	if key == "" {
		a.geminiChecking = false
		a.geminiCheckOK = false
		a.geminiCheckError = "API key is required"
		a.setNoteLocked(a.geminiCheckError)
		a.mu.Unlock()
		return
	}
	a.geminiChecking = true
	a.geminiCheckOK = false
	a.geminiCheckError = ""
	a.mu.Unlock()

	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		req, err := http.NewRequestWithContext(ctx, http.MethodGet,
			"https://generativelanguage.googleapis.com/v1beta/models", nil)
		if err != nil {
			a.failGemini(seq, err.Error())
			return
		}
		req.Header.Set("x-goog-api-key", key)
		resp, err := geminiHTTPClient.Do(req)
		if err != nil {
			a.failGemini(seq, err.Error())
			return
		}
		defer resp.Body.Close()
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
		if resp.StatusCode == http.StatusOK {
			a.mu.Lock()
			if seq != a.geminiSeq {
				a.mu.Unlock()
				return
			}
			a.geminiChecking = false
			a.geminiCheckOK = true
			a.geminiCheckError = ""
			a.setNoteLocked("Gemini API key verified.")
			a.mu.Unlock()
			return
		}
		message := "HTTP " + strconv.Itoa(resp.StatusCode)
		var parsed geminiErrorResponse
		if json.Unmarshal(body, &parsed) == nil && strings.TrimSpace(parsed.Error.Message) != "" {
			message = message + ": " + strings.TrimSpace(parsed.Error.Message)
		} else if text := strings.TrimSpace(string(body)); text != "" {
			if len(text) > 160 {
				text = text[:160]
			}
			message = message + ": " + text
		}
		a.failGemini(seq, message)
	}()
}

func (a *App) failLyricsServer(seq uint64, message string) {
	a.mu.Lock()
	if seq != a.lyricsServerSeq {
		a.mu.Unlock()
		return
	}
	a.lyricsServerTesting = false
	a.lyricsServerCheckOK = false
	a.lyricsServerCheckError = message
	a.setNoteLocked(message)
	a.mu.Unlock()
}

func (a *App) TestLyricsServerSignIn() {
	cfg := a.Cfg.View()
	appSecret := a.Secrets.Get(secrets.GlobalKey)
	a.mu.Lock()
	server := a.server
	serverSecret := a.Secrets.Get(server.ID)
	a.lyricsServerSeq++
	seq := a.lyricsServerSeq
	a.lyricsServerTesting = true
	a.lyricsServerCheckOK = false
	a.lyricsServerCheckError = ""
	a.mu.Unlock()

	address := strings.TrimSpace(cfg.LyricsServerAddress)
	if address == "" {
		address = strings.TrimSpace(server.URL)
	}
	if address != "" && !strings.Contains(address, "://") {
		address = "http://" + address
	}
	address = strings.TrimRight(address, "/")

	configuredUser := strings.TrimSpace(cfg.LyricsServerUser)
	user := configuredUser
	if user == "" {
		user = strings.TrimSpace(server.Username)
	}
	password := appSecret.LyricsServerPassword
	if configuredUser == "" && strings.TrimSpace(serverSecret.Password) != "" {
		password = serverSecret.Password
	}

	if address == "" {
		a.failLyricsServer(seq, "server address is required")
		return
	}
	if user == "" || strings.TrimSpace(password) == "" {
		a.failLyricsServer(seq, "not signed in")
		return
	}

	go func() {
		payload, _ := json.Marshal(struct {
			Username  string `json:"username"`
			Password  string `json:"password"`
			Recaptcha string `json:"recaptcha"`
		}{Username: user, Password: password, Recaptcha: ""})
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		req, err := http.NewRequestWithContext(ctx, http.MethodPost, address+"/api/login", bytes.NewReader(payload))
		if err != nil {
			a.failLyricsServer(seq, err.Error())
			return
		}
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		resp, err := lyricsServerHTTPClient.Do(req)
		if err != nil {
			a.failLyricsServer(seq, err.Error())
			return
		}
		defer resp.Body.Close()
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 64<<10))
		if resp.StatusCode == http.StatusOK && len(bytes.TrimSpace(body)) > 0 {
			a.mu.Lock()
			if seq != a.lyricsServerSeq {
				a.mu.Unlock()
				return
			}
			a.lyricsServerTesting = false
			a.lyricsServerCheckOK = true
			a.lyricsServerCheckError = ""
			a.setNoteLocked("Lyrics server connected.")
			a.mu.Unlock()
			return
		}
		if resp.StatusCode != http.StatusOK {
			a.failLyricsServer(seq, "HTTP "+strconv.Itoa(resp.StatusCode))
			return
		}
		a.failLyricsServer(seq, "empty response")
	}()
}

func (a *App) ClearLogs() {
	a.mu.Lock()
	a.logs = nil
	a.note = "Logs cleared."
	a.mu.Unlock()
}

func (a *App) OpenURL(raw string) error {
	raw = strings.TrimSpace(raw)
	if !strings.HasPrefix(raw, "http://") && !strings.HasPrefix(raw, "https://") {
		return errors.New("URL must start with http:// or https://")
	}
	if runtime.GOOS == "windows" {
		return exec.Command("rundll32", "url.dll,FileProtocolHandler", raw).Start()
	}
	return exec.Command("xdg-open", raw).Start()
}
