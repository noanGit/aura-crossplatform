package gioapp

import (
	"bytes"
	"container/list"
	"fmt"
	"hash/fnv"
	"image"
	"image/color"
	"image/draw"
	_ "image/gif"
	_ "image/jpeg"
	_ "image/png"
	"math"
	"os"
	"strings"
	"sync"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
	"github.com/noanGit/aura-crossplatform/linux/ui/assets"

	"gioui.org/f32"
	"gioui.org/font"
	"gioui.org/font/gofont"
	"gioui.org/font/opentype"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/text"
	"gioui.org/unit"
	"gioui.org/widget"
)

var (
	colBase          = color.NRGBA{R: 0x12, G: 0x12, B: 0x12, A: 0xff}
	colBaseDeep      = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0xff}
	colText          = color.NRGBA{R: 0xF2, G: 0xF2, B: 0xF4, A: 0xff}
	colTextDim       = color.NRGBA{R: 0xA9, G: 0xA9, B: 0xB2, A: 0xff}
	colMuted         = color.NRGBA{R: 0x7C, G: 0x7C, B: 0x84, A: 0xff}
	colFaint         = color.NRGBA{R: 0x56, G: 0x56, B: 0x5D, A: 0xff}
	colGlassTop      = color.NRGBA{R: 0x2B, G: 0x2B, B: 0x2E, A: 0xF2}
	colGlassBot      = color.NRGBA{R: 0x1F, G: 0x1F, B: 0x22, A: 0xF6}
	colGlassHi       = whiteA(0x22)
	colGlassEdge     = whiteA(0x14)
	colTrackBg       = whiteA(0x30)
	colGlassBase     = color.NRGBA{R: 0x15, G: 0x14, B: 0x1A, A: 0xEE}
	colGridFine      = color.NRGBA{R: 255, G: 255, B: 255, A: 1}
	colGridFirm      = color.NRGBA{R: 255, G: 255, B: 255, A: 2}
	lightThemeActive bool
	paletteInit      bool
)

// resolveLightAppearance maps the built-in appearance setting to the palette.
// "system" follows common desktop hints, falling back to Aura's dark-first look.
func resolveLightAppearance(mode string) bool {
	switch strings.ToLower(strings.TrimSpace(mode)) {
	case "light":
		return true
	case "dark":
		return false
	case "system":
		if v := strings.ToLower(strings.TrimSpace(os.Getenv("AURA_LIGHT"))); v == "1" || v == "true" || v == "yes" {
			return true
		}
		gtk := strings.ToLower(os.Getenv("GTK_THEME"))
		return strings.Contains(gtk, "light") || strings.Contains(gtk, "adwaita")
	default:
		return false
	}
}

func applyThemePalette(light bool) {
	if paletteInit && lightThemeActive == light {
		return
	}
	paletteInit = true
	lightThemeActive = light
	if light {
		colBase = color.NRGBA{R: 0xF5, G: 0xF5, B: 0xF7, A: 0xFF}
		colBaseDeep = color.NRGBA{R: 0xE5, G: 0xE5, B: 0xEA, A: 0xFF}
		colText = color.NRGBA{R: 0x1C, G: 0x1C, B: 0x1E, A: 0xFF}
		colTextDim = color.NRGBA{R: 0x3A, G: 0x3A, B: 0x3C, A: 0xFF}
		colMuted = color.NRGBA{R: 0x63, G: 0x63, B: 0x66, A: 0xFF}
		colFaint = color.NRGBA{R: 0x8E, G: 0x8E, B: 0x93, A: 0xFF}
		colGlassTop = color.NRGBA{R: 0xFF, G: 0xFF, B: 0xFF, A: 0xF5}
		colGlassBot = color.NRGBA{R: 0xEC, G: 0xEC, B: 0xF0, A: 0xF8}
		colGlassHi = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x1C}
		colGlassEdge = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x10}
		colTrackBg = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x22}
		colGlassBase = color.NRGBA{R: 0xFF, G: 0xFF, B: 0xFF, A: 0xEE}
		colGridFine = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x08}
		colGridFirm = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x12}
		return
	}
	colBase = color.NRGBA{R: 0x12, G: 0x12, B: 0x12, A: 0xFF}
	colBaseDeep = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0xFF}
	colText = color.NRGBA{R: 0xF2, G: 0xF2, B: 0xF4, A: 0xFF}
	colTextDim = color.NRGBA{R: 0xA9, G: 0xA9, B: 0xB2, A: 0xFF}
	colMuted = color.NRGBA{R: 0x7C, G: 0x7C, B: 0x84, A: 0xFF}
	colFaint = color.NRGBA{R: 0x56, G: 0x56, B: 0x5D, A: 0xFF}
	colGlassTop = color.NRGBA{R: 0x2B, G: 0x2B, B: 0x2E, A: 0xF2}
	colGlassBot = color.NRGBA{R: 0x1F, G: 0x1F, B: 0x22, A: 0xF6}
	colGlassHi = whiteA(0x22)
	colGlassEdge = whiteA(0x14)
	colTrackBg = whiteA(0x30)
	colGlassBase = color.NRGBA{R: 0x15, G: 0x14, B: 0x1A, A: 0xEE}
	colGridFine = color.NRGBA{R: 0xFF, G: 0xFF, B: 0xFF, A: 1}
	colGridFirm = color.NRGBA{R: 0xFF, G: 0xFF, B: 0xFF, A: 2}
}

const (
	iconLight = "light"
	iconMuted = "muted"
	iconDark  = "dark"
)

var iconAliases = map[string]string{
	"go-home-symbolic":                   "home",
	"starred-symbolic":                   "sparkle",
	"network-wireless-symbolic":          "radar",
	"view-grid-symbolic":                 "grid",
	"folder-music-symbolic":              "note",
	"view-list-symbolic":                 "playlist",
	"queue-symbolic":                     "queue",
	"lyrics-symbolic":                    "lyrics",
	"view-refresh-symbolic":              "repeat",
	"media-optical-symbolic":             "disc",
	"system-users-symbolic":              "person",
	"emblem-favorite-symbolic":           "heart",
	"folder-download-symbolic":           "download",
	"view-dual-symbolic":                 "sidebar",
	"network-server-symbolic":            "server",
	"go-next-symbolic":                   "chevron-right",
	"go-previous-symbolic":               "chevron-left",
	"emblem-system-symbolic":             "gear",
	"open-menu-symbolic":                 "menu",
	"media-playback-start-symbolic":      "play",
	"media-playback-pause-symbolic":      "pause",
	"media-skip-backward-symbolic":       "prev",
	"media-skip-forward-symbolic":        "next",
	"media-playlist-shuffle-symbolic":    "shuffle",
	"media-playlist-repeat-symbolic":     "repeat",
	"media-playlist-repeat-one-symbolic": "repeat-one",
	"audio-volume-high-symbolic":         "volume",
	"view-fullscreen-symbolic":           "fullscreen",
	"window-close-symbolic":              "close",
	"system-search-symbolic":             "search",
}

func canonicalIcon(name string) string {
	if v, ok := iconAliases[name]; ok {
		return v
	}
	return name
}

func nearestIconSize(size int) int {
	sizes := []int{14, 15, 16, 18, 22}
	best := sizes[0]
	bestDiff := absInt(size - best)
	for _, candidate := range sizes[1:] {
		if diff := absInt(size - candidate); diff < bestDiff {
			best = candidate
			bestDiff = diff
		}
	}
	return best
}

func absInt(v int) int {
	if v < 0 {
		return -v
	}
	return v
}

type imageEntry struct {
	op   paint.ImageOp
	size image.Point
	rgba *image.RGBA
}

// lruCache is a small generic LRU map. It is not internally synchronised;
// callers protect it with their own mutex (or use it from the UI goroutine).
type lruCache[K comparable, V any] struct {
	max   int
	ll    *list.List
	items map[K]*list.Element
}

type lruItem[K comparable, V any] struct {
	key K
	val V
}

func newLRU[K comparable, V any](max int) *lruCache[K, V] {
	return &lruCache[K, V]{max: max, ll: list.New(), items: map[K]*list.Element{}}
}

func (c *lruCache[K, V]) get(key K) (V, bool) {
	var zero V
	if c == nil || c.items == nil {
		return zero, false
	}
	if el, ok := c.items[key]; ok {
		c.ll.MoveToFront(el)
		return el.Value.(*lruItem[K, V]).val, true
	}
	return zero, false
}

func (c *lruCache[K, V]) put(key K, val V) {
	if c == nil {
		return
	}
	if c.ll == nil {
		c.ll = list.New()
	}
	if c.items == nil {
		c.items = map[K]*list.Element{}
	}
	if el, ok := c.items[key]; ok {
		el.Value.(*lruItem[K, V]).val = val
		c.ll.MoveToFront(el)
		return
	}
	el := c.ll.PushFront(&lruItem[K, V]{key: key, val: val})
	c.items[key] = el
	if c.max > 0 && c.ll.Len() > c.max {
		oldest := c.ll.Back()
		if oldest != nil {
			c.ll.Remove(oldest)
			delete(c.items, oldest.Value.(*lruItem[K, V]).key)
		}
	}
}

func (c *lruCache[K, V]) remove(key K) bool {
	if c == nil || c.items == nil {
		return false
	}
	if el, ok := c.items[key]; ok {
		c.ll.Remove(el)
		delete(c.items, key)
		return true
	}
	return false
}

func (c *lruCache[K, V]) clear() {
	if c == nil {
		return
	}
	c.ll = list.New()
	c.items = map[K]*list.Element{}
}

type imageStore struct {
	mu         sync.Mutex
	images     *lruCache[string, *imageEntry]
	icons      *lruCache[string, *imageEntry]
	tints      *lruCache[string, *imageEntry]
	blurs      *lruCache[string, *imageEntry]
	hoverBlurs *lruCache[string, *imageEntry]
	embedded   *lruCache[string, *imageEntry]

	async   bool
	onReady func()
	pending map[string]bool
	failed  map[string]time.Time
	evicted map[string]bool
}

func newImageStore() *imageStore {
	return &imageStore{
		images:     newLRU[string, *imageEntry](96),
		icons:      newLRU[string, *imageEntry](256),
		tints:      newLRU[string, *imageEntry](512),
		blurs:      newLRU[string, *imageEntry](16),
		hoverBlurs: newLRU[string, *imageEntry](192),
		embedded:   newLRU[string, *imageEntry](64),
		pending:    map[string]bool{},
		failed:     map[string]time.Time{},
		evicted:    map[string]bool{},
	}
}

func decodeImage(data []byte) (*image.RGBA, image.Point, error) {
	src, _, err := image.Decode(bytes.NewReader(data))
	if err != nil {
		if frame, werr := decodeAnimatedWebPFirstFrame(data); werr == nil {
			src, err = frame, nil
		}
	}
	if err != nil {
		return nil, image.Point{}, err
	}
	b := src.Bounds()
	dst := image.NewRGBA(image.Rect(0, 0, b.Dx(), b.Dy()))
	draw.Draw(dst, dst.Bounds(), src, b.Min, draw.Src)
	return dst, image.Pt(b.Dx(), b.Dy()), nil
}

func (s *imageStore) notifyReady() {
	if s.onReady != nil {
		s.onReady()
	}
}

// beginAsyncLocked marks key as in flight. It returns false when work is
// already pending or recently failed, so hot draw loops never spawn duplicate
// decoders.
func (s *imageStore) beginAsyncLocked(key string) bool {
	if s.pending == nil {
		s.pending = map[string]bool{}
	}
	if s.pending[key] {
		return false
	}
	if s.failed != nil {
		if t, ok := s.failed[key]; ok && time.Since(t) < 5*time.Second {
			return false
		}
	}
	s.pending[key] = true
	return true
}

func (s *imageStore) finishAsyncLocked(key string, ok bool) {
	delete(s.pending, key)
	if !ok {
		if s.failed == nil {
			s.failed = map[string]time.Time{}
		}
		if len(s.failed) > 256 {
			for k := range s.failed {
				delete(s.failed, k)
				break
			}
		}
		s.failed[key] = time.Now()
	} else {
		delete(s.failed, key)
	}
}

// evictCover drops a decoded cover (and its derived blur textures) from
// memory. Disk cache files are intentionally left intact.
func (s *imageStore) evictCover(path string) {
	if s == nil || path == "" {
		return
	}
	s.mu.Lock()
	s.images.remove(path)
	s.hoverBlurs.remove(path)
	s.blurs.remove(path)
	if s.pending["cover:"+path] {
		if s.evicted == nil {
			s.evicted = map[string]bool{}
		}
		s.evicted[path] = true
	}
	s.mu.Unlock()
}

func (s *imageStore) touchCover(path string) {
	if s == nil || path == "" {
		return
	}
	s.mu.Lock()
	_, _ = s.images.get(path)
	s.mu.Unlock()
}

func (s *imageStore) iconTint(name string, size int, tint color.NRGBA) *imageEntry {
	key := canonicalIcon(name)
	if key == "" {
		key = "disc"
	}
	size = nearestIconSize(size)
	cacheKey := fmt.Sprintf("%s_%d_#%02x%02x%02x", key, size, tint.R, tint.G, tint.B)
	s.mu.Lock()
	if e, ok := s.tints.get(cacheKey); ok {
		s.mu.Unlock()
		return e
	}
	s.mu.Unlock()
	base := s.icon(name, size, iconLight)
	if base == nil {
		return nil
	}
	// Re-read the asset mask and colourise it.
	data, err := assets.FS.ReadFile(fmt.Sprintf("icons/%s_%d_%s.png", key, size, iconLight))
	if err != nil {
		return base
	}
	src, _, err := image.Decode(bytes.NewReader(data))
	if err != nil {
		return base
	}
	b := src.Bounds()
	img := image.NewNRGBA(image.Rect(0, 0, b.Dx(), b.Dy()))
	for y := 0; y < b.Dy(); y++ {
		for x := 0; x < b.Dx(); x++ {
			_, _, _, a := src.At(b.Min.X+x, b.Min.Y+y).RGBA()
			img.SetNRGBA(x, y, color.NRGBA{R: tint.R, G: tint.G, B: tint.B, A: uint8(a >> 8)})
		}
	}
	e := &imageEntry{op: paint.NewImageOp(img), size: image.Pt(b.Dx(), b.Dy())}
	s.mu.Lock()
	if existing, ok := s.tints.get(cacheKey); ok {
		s.mu.Unlock()
		return existing
	}
	s.tints.put(cacheKey, e)
	s.mu.Unlock()
	return e
}

func downsampleBlur(rgba *image.RGBA, pt image.Point, n, radius, passes int) *imageEntry {
	if rgba == nil || pt.X <= 0 || pt.Y <= 0 {
		return nil
	}
	work := image.NewNRGBA(image.Rect(0, 0, n, n))
	for sy := 0; sy < n; sy++ {
		for sx := 0; sx < n; sx++ {
			var r, g, b, count uint32
			x0 := sx * pt.X / n
			x1 := (sx + 1) * pt.X / n
			y0 := sy * pt.Y / n
			y1 := (sy + 1) * pt.Y / n
			if x1 <= x0 {
				x1 = x0 + 1
			}
			if y1 <= y0 {
				y1 = y0 + 1
			}
			for y := y0; y < y1 && y < pt.Y; y++ {
				for x := x0; x < x1 && x < pt.X; x++ {
					c := rgba.RGBAAt(x, y)
					r += uint32(c.R)
					g += uint32(c.G)
					b += uint32(c.B)
					count++
				}
			}
			if count == 0 {
				count = 1
			}
			work.SetNRGBA(sx, sy, color.NRGBA{R: uint8(r / count), G: uint8(g / count), B: uint8(b / count), A: 0xff})
		}
	}
	boxBlurNRGBA(work, radius, passes)
	return &imageEntry{op: paint.NewImageOp(work), size: image.Pt(n, n)}
}

// blurred creates a genuinely smoothed backdrop for Now Playing: the cover is
// area-downsampled to a work image, then averaged with three separable box-blur
// passes. Keeping a few hundred pixels of smooth gradient avoids both the old
// 14px mosaic and the blocky cell edges of an upscaled tiny preview. In async
// mode the work runs off the UI thread and triggers a redraw when ready.
func (s *imageStore) blurred(coverPath string) *imageEntry {
	s.mu.Lock()
	if e, ok := s.blurs.get(coverPath); ok {
		s.mu.Unlock()
		return e
	}
	async := s.async
	if async && !s.beginAsyncLocked("blur:"+coverPath) {
		s.mu.Unlock()
		return nil
	}
	if async {
		base, ok := s.images.get(coverPath)
		s.mu.Unlock()
		if !ok || base == nil || base.rgba == nil {
			s.mu.Lock()
			delete(s.pending, "blur:"+coverPath)
			s.mu.Unlock()
			s.cover(coverPath)
			return nil
		}
		rgba, pt := base.rgba, base.size
		go func() {
			e := downsampleBlur(rgba, pt, 384, 20, 3)
			s.mu.Lock()
			if existing, ok := s.blurs.get(coverPath); ok {
				e = existing
			} else if e != nil {
				s.blurs.put(coverPath, e)
			}
			s.finishAsyncLocked("blur:"+coverPath, e != nil)
			s.mu.Unlock()
			if e != nil {
				s.notifyReady()
			}
		}()
		return nil
	}
	s.mu.Unlock()
	base := s.cover(coverPath)
	if base == nil || base.rgba == nil {
		return nil
	}
	e := downsampleBlur(base.rgba, base.size, 384, 20, 3)
	s.mu.Lock()
	if existing, ok := s.blurs.get(coverPath); ok {
		s.mu.Unlock()
		return existing
	}
	if e != nil {
		s.blurs.put(coverPath, e)
	}
	s.mu.Unlock()
	return e
}

const hoverBlurSize = 96

// hoverBlurred returns a cached, lightly blurred small copy of a cover for the
// hover state on cover cards. The result is area-downsampled and blurred once,
// then scaled up by the cover painter; it is computed lazily per cover path and
// shared across every card showing that artwork.
func (s *imageStore) hoverBlurred(coverPath string) *imageEntry {
	s.mu.Lock()
	if e, ok := s.hoverBlurs.get(coverPath); ok {
		s.mu.Unlock()
		return e
	}
	async := s.async
	if async && !s.beginAsyncLocked("hover:"+coverPath) {
		s.mu.Unlock()
		return nil
	}
	if async {
		base, ok := s.images.get(coverPath)
		s.mu.Unlock()
		if !ok || base == nil || base.rgba == nil || base.size.X <= 0 || base.size.Y <= 0 {
			s.mu.Lock()
			delete(s.pending, "hover:"+coverPath)
			s.mu.Unlock()
			return nil
		}
		rgba, pt := base.rgba, base.size
		go func() {
			e := downsampleBlur(rgba, pt, hoverBlurSize, 2, 1)
			s.mu.Lock()
			if existing, ok := s.hoverBlurs.get(coverPath); ok {
				e = existing
			} else if e != nil {
				s.hoverBlurs.put(coverPath, e)
			}
			s.finishAsyncLocked("hover:"+coverPath, e != nil)
			s.mu.Unlock()
			if e != nil {
				s.notifyReady()
			}
		}()
		return nil
	}
	s.mu.Unlock()
	base := s.cover(coverPath)
	if base == nil || base.rgba == nil || base.size.X <= 0 || base.size.Y <= 0 {
		return nil
	}
	e := downsampleBlur(base.rgba, base.size, hoverBlurSize, 2, 1)
	s.mu.Lock()
	if existing, ok := s.hoverBlurs.get(coverPath); ok {
		s.mu.Unlock()
		return existing
	}
	if e != nil {
		s.hoverBlurs.put(coverPath, e)
	}
	s.mu.Unlock()
	return e
}

// boxBlurNRGBA applies a separable, edge-clamped box blur in place. Repeating it
// three times approximates a Gaussian and produces soft gradients without the
// hard cells of a nearest/linear upscaled thumbnail.
func boxBlurNRGBA(img *image.NRGBA, radius, passes int) {
	if radius <= 0 || passes <= 0 {
		return
	}
	w, h := img.Rect.Dx(), img.Rect.Dy()
	if w <= 1 || h <= 1 {
		return
	}
	tmp := image.NewNRGBA(image.Rect(0, 0, w, h))
	prefix := make([][3]int64, maxInt(w, h)+1)
	for pass := 0; pass < passes; pass++ {
		// Horizontal pass: img -> tmp.
		for y := 0; y < h; y++ {
			rowOff := y * img.Stride
			prefix[0] = [3]int64{}
			for x := 0; x < w; x++ {
				off := rowOff + x*4
				prefix[x+1] = [3]int64{
					prefix[x][0] + int64(img.Pix[off]),
					prefix[x][1] + int64(img.Pix[off+1]),
					prefix[x][2] + int64(img.Pix[off+2]),
				}
			}
			for x := 0; x < w; x++ {
				lo, hi := x-radius, x+radius+1
				if lo < 0 {
					lo = 0
				}
				if hi > w {
					hi = w
				}
				count := int64(hi - lo)
				out := tmp.Pix[y*tmp.Stride+x*4:]
				out[0] = uint8((prefix[hi][0] - prefix[lo][0]) / count)
				out[1] = uint8((prefix[hi][1] - prefix[lo][1]) / count)
				out[2] = uint8((prefix[hi][2] - prefix[lo][2]) / count)
				out[3] = 0xff
			}
		}
		// Vertical pass: tmp -> img.
		for x := 0; x < w; x++ {
			prefix[0] = [3]int64{}
			for y := 0; y < h; y++ {
				off := y*tmp.Stride + x*4
				prefix[y+1] = [3]int64{
					prefix[y][0] + int64(tmp.Pix[off]),
					prefix[y][1] + int64(tmp.Pix[off+1]),
					prefix[y][2] + int64(tmp.Pix[off+2]),
				}
			}
			for y := 0; y < h; y++ {
				lo, hi := y-radius, y+radius+1
				if lo < 0 {
					lo = 0
				}
				if hi > h {
					hi = h
				}
				count := int64(hi - lo)
				out := img.Pix[y*img.Stride+x*4:]
				out[0] = uint8((prefix[hi][0] - prefix[lo][0]) / count)
				out[1] = uint8((prefix[hi][1] - prefix[lo][1]) / count)
				out[2] = uint8((prefix[hi][2] - prefix[lo][2]) / count)
				out[3] = 0xff
			}
		}
	}
}

func (s *imageStore) icon(name string, size int, colorName string) *imageEntry {
	key := canonicalIcon(name)
	if key == "" {
		key = "disc"
	}
	size = nearestIconSize(size)
	path := fmt.Sprintf("icons/%s_%d_%s.png", key, size, colorName)
	s.mu.Lock()
	if e, ok := s.icons.get(path); ok {
		s.mu.Unlock()
		return e
	}
	s.mu.Unlock()
	data, err := assets.FS.ReadFile(path)
	if err != nil {
		data, err = assets.FS.ReadFile(fmt.Sprintf("icons/disc_%d_%s.png", size, colorName))
		if err != nil {
			return nil
		}
	}
	rgba, pt, err := decodeImage(data)
	if err != nil {
		return nil
	}
	e := &imageEntry{op: paint.NewImageOp(rgba), size: pt, rgba: rgba}
	s.mu.Lock()
	if existing, ok := s.icons.get(path); ok {
		s.mu.Unlock()
		return existing
	}
	s.icons.put(path, e)
	s.mu.Unlock()
	return e
}

// embedded loads and caches an image bundled in ui/assets.
func (s *imageStore) embeddedAsset(name string) *imageEntry {
	s.mu.Lock()
	if e, ok := s.embedded.get(name); ok {
		s.mu.Unlock()
		return e
	}
	s.mu.Unlock()
	data, err := assets.FS.ReadFile(name)
	if err != nil {
		return nil
	}
	rgba, pt, err := decodeImage(data)
	if err != nil {
		return nil
	}
	e := &imageEntry{op: paint.NewImageOp(rgba), size: pt, rgba: rgba}
	s.mu.Lock()
	if existing, ok := s.embedded.get(name); ok {
		s.mu.Unlock()
		return existing
	}
	s.embedded.put(name, e)
	s.mu.Unlock()
	return e
}

func (s *imageStore) cover(path string) *imageEntry {
	s.mu.Lock()
	if s.evicted != nil {
		delete(s.evicted, path)
	}
	if e, ok := s.images.get(path); ok {
		s.mu.Unlock()
		return e
	}
	if s.async {
		if !s.beginAsyncLocked("cover:" + path) {
			s.mu.Unlock()
			return nil
		}
		s.mu.Unlock()
		go func() {
			var e *imageEntry
			if data, err := os.ReadFile(path); err == nil {
				if rgba, pt, err := decodeImage(data); err == nil {
					e = &imageEntry{op: paint.NewImageOp(rgba), size: pt, rgba: rgba}
				}
			}
			s.mu.Lock()
			if s.evicted != nil && s.evicted[path] {
				delete(s.evicted, path)
				delete(s.pending, "cover:"+path)
				e = nil
				s.mu.Unlock()
				return
			}
			if existing, ok := s.images.get(path); ok {
				e = existing
			} else if e != nil {
				s.images.put(path, e)
			}
			s.finishAsyncLocked("cover:"+path, e != nil)
			s.mu.Unlock()
			if e != nil {
				s.notifyReady()
			}
		}()
		return nil
	}
	s.mu.Unlock()
	data, err := os.ReadFile(path)
	if err != nil {
		return nil
	}
	rgba, pt, err := decodeImage(data)
	if err != nil {
		return nil
	}
	e := &imageEntry{op: paint.NewImageOp(rgba), size: pt, rgba: rgba}
	s.mu.Lock()
	if existing, ok := s.images.get(path); ok {
		s.mu.Unlock()
		return existing
	}
	s.images.put(path, e)
	s.mu.Unlock()
	return e
}

func loadFonts() []font.FontFace {
	collection := append([]font.FontFace{}, gofont.Collection()...)
	for _, name := range []string{
		"fonts/VavinCondensed-Regular-Latin.ttf",
		"fonts/VavinCondensed-Bold-Latin.ttf",
		// CJK fallback: Source Han Sans JP covers kana, Japanese kanji and
		// common Han ideographs, matching the clean sans-serif body face.
		"fonts/SourceHanSansJP-Regular.otf",
		"fonts/SourceHanSansJP-Bold.otf",
	} {
		data, err := assets.FS.ReadFile(name)
		if err != nil {
			continue
		}
		faces, err := opentype.ParseCollection(data)
		if err != nil {
			continue
		}
		collection = append(collection, faces...)
	}
	return collection
}

func headingFont(bold bool) font.Font {
	// .auraDisplay uses Vavin Condensed Regular at every size; the optical scale is
	// applied by callers when choosing display point sizes.
	_ = bold
	return font.Font{Typeface: "Vavin Condensed", Weight: font.Normal}
}

func textFont(bold bool) font.Font {
	f := font.Font{Typeface: "Go", Weight: font.Normal}
	if bold {
		f.Weight = font.Bold
	}
	return f
}

// --- Theme helpers ---

type uiTheme struct {
	accent   color.NRGBA
	accentFg color.NRGBA
	accentR  float64
	accentG  float64
	accentB  float64
	comp     color.NRGBA
}

func makeTheme(snap appcore.Snapshot) uiTheme {
	applyThemePalette(resolveLightAppearance(snap.Cfg.Appearance))
	r, g, b := snap.AccentR, snap.AccentG, snap.AccentB
	_, right := appcore.AccentPair(snap.Accent)
	accent := color.NRGBA{R: uint8(clamp01(r) * 255), G: uint8(clamp01(g) * 255), B: uint8(clamp01(b) * 255), A: 255}
	comp := color.NRGBA{R: uint8(clamp01(right[0]) * 255), G: uint8(clamp01(right[1]) * 255), B: uint8(clamp01(right[2]) * 255), A: 255}
	lum := 0.2126*r + 0.7152*g + 0.0722*b
	fg := colText
	iconColor := iconLight
	if lum > 0.58 {
		fg = color.NRGBA{R: 0x1A, G: 0x15, B: 0x18, A: 255}
		iconColor = iconDark
	}
	_ = iconColor
	return uiTheme{accent: accent, accentFg: fg, accentR: r, accentG: g, accentB: b, comp: comp}
}

func srgbToLinear(v float64) float64 {
	if v <= 0.04045 {
		return v / 12.92
	}
	return math.Pow((v+0.055)/1.055, 2.4)
}

func linearToSRGB(v float64) float64 {
	if v <= 0 {
		return 0
	}
	if v >= 1 {
		return 1
	}
	if v <= 0.0031308 {
		return 12.92 * v
	}
	return 1.055*math.Pow(v, 1/2.4) - 0.055
}

// Gio blends in linear light; whiteA converts a perceptual (sRGB) white opacity
// into the linear alpha that produces the same result over our dark canvas.
func whiteA(srgbAlpha uint8) color.NRGBA {
	a := float64(srgbAlpha) / 255
	const dstSRGB = 0.09
	dstLin := srgbToLinear(dstSRGB)
	targetLin := srgbToLinear(a + (1-a)*dstSRGB)
	lin := (targetLin - dstLin) / (1 - dstLin)
	if lin < 0 {
		lin = 0
	}
	if lin > 1 {
		lin = 1
	}
	return color.NRGBA{R: 255, G: 255, B: 0xFF, A: uint8(lin*255 + 0.5)}
}

// surfaceA is a subtle overlay that follows the active palette: a white wash on
// the dark canvas, a soft black wash on the light one.
func surfaceA(srgbAlpha uint8) color.NRGBA {
	if lightThemeActive {
		return color.NRGBA{R: 0, G: 0, B: 0, A: srgbAlpha}
	}
	return whiteA(srgbAlpha)
}

// hoverA returns a hover overlay: light wash on the dark canvas, a stronger
// dark wash on the light one so hovered rows stay clearly visible.
func hoverA(srgbAlpha uint8) color.NRGBA {
	if lightThemeActive {
		a := int(srgbAlpha)*2 + 8
		if a > 255 {
			a = 255
		}
		return color.NRGBA{R: 0, G: 0, B: 0, A: uint8(a)}
	}
	return whiteA(srgbAlpha)
}

// textAlphaA returns primary text at a perceptual opacity: light text over
// the dark canvas, dark ink over the light one.
func textAlphaA(srgbAlpha uint8) color.NRGBA {
	if lightThemeActive {
		c := colText
		c.A = srgbAlpha
		return c
	}
	return whiteA(srgbAlpha)
}

// accentOpacity converts a perceptual accent opacity over the dark canvas into Gio's
// linear-light alpha, keeping the gradient as subtle as the macOS original.
func accentOpacity(c color.NRGBA, srgbA float64) color.NRGBA {
	const dstSRGB = 0.09
	dstLin := srgbToLinear(dstSRGB)
	srcLin := srgbToLinear(float64(c.R) / 255)
	targetLin := srgbToLinear(srgbA*float64(c.R)/255 + (1-srgbA)*dstSRGB)
	a := 0.0
	if srcLin > dstLin+0.0001 {
		a = (targetLin - dstLin) / (srcLin - dstLin)
	}
	if a < 0 {
		a = 0
	}
	if a > 1 {
		a = 1
	}
	c.A = uint8(a*255 + 0.5)
	return c
}

func clamp01(v float64) float64 {
	if v < 0 {
		return 0
	}
	if v > 1 {
		return 1
	}
	return v
}

func withAlpha(c color.NRGBA, a uint8) color.NRGBA {
	c.A = a
	return c
}

func accentIconColor(snap appcore.Snapshot) string {
	lum := 0.2126*snap.AccentR + 0.7152*snap.AccentG + 0.0722*snap.AccentB
	if lum > 0.58 {
		return iconDark
	}
	return iconLight
}

func (th uiTheme) accentAlpha(a uint8) color.NRGBA {
	c := th.accent
	c.A = a
	return c
}

const hoverAnimDuration = 0.18 // seconds for both hover-in and hover-out

// smoothHover01 eases a linear hover animation progress (0..1).
func smoothHover01(t float32) float32 {
	t = clampF(t, 0, 1)
	return t * t * (3 - 2*t)
}

func lerpByte(a, b uint8, t float32) uint8 {
	if t <= 0 {
		return a
	}
	if t >= 1 {
		return b
	}
	return uint8(float32(a) + (float32(b)-float32(a))*t + 0.5)
}

// hoverMix interpolates between a resting and hovered colour by progress t.
func hoverMix(a, b color.NRGBA, t float32) color.NRGBA {
	if t <= 0 {
		return a
	}
	if t >= 1 {
		return b
	}
	return lerpN(a, b, t)
}

// fadeAlpha scales a colour's alpha by progress t.
func fadeAlpha(c color.NRGBA, t float32) color.NRGBA {
	c.A = lerpByte(0, c.A, clampF(t, 0, 1))
	return c
}

func lerpN(c1, c2 color.NRGBA, t float32) color.NRGBA {
	if t < 0 {
		t = 0
	} else if t > 1 {
		t = 1
	}
	mix := func(a, b uint8) uint8 { return uint8(float32(a) + (float32(b)-float32(a))*t) }
	return color.NRGBA{R: mix(c1.R, c2.R), G: mix(c1.G, c2.G), B: mix(c1.B, c2.B), A: mix(c1.A, c2.A)}
}

func coverClass(key string) int {
	h := fnv.New32a()
	_, _ = h.Write([]byte(key))
	return int(h.Sum32() % 8)
}

func initials(title string) string {
	words := strings.Fields(strings.TrimSpace(title))
	if len(words) == 0 {
		return "?"
	}
	out := ""
	for _, word := range words {
		r := []rune(word)
		if len(r) == 0 {
			continue
		}
		out += strings.ToUpper(string(r[0]))
		if len([]rune(out)) >= 2 {
			break
		}
	}
	if out == "" {
		return "?"
	}
	return out
}

func coverColors(key string) (color.NRGBA, color.NRGBA) {
	palettes := [][2]color.NRGBA{
		{{R: 0x3B, G: 0x1D, B: 0x2C, A: 0xff}, {R: 0x1A, G: 0x18, B: 0x24, A: 0xff}},
		{{R: 0x1F, G: 0x31, B: 0x44, A: 0xff}, {R: 0x14, G: 0x1A, B: 0x26, A: 0xff}},
		{{R: 0x2A, G: 0x24, B: 0x46, A: 0xff}, {R: 0x16, G: 0x15, B: 0x24, A: 0xff}},
		{{R: 0x1D, G: 0x3A, B: 0x35, A: 0xff}, {R: 0x12, G: 0x1C, B: 0x1B, A: 0xff}},
		{{R: 0x42, G: 0x2C, B: 0x1B, A: 0xff}, {R: 0x20, G: 0x18, B: 0x12, A: 0xff}},
		{{R: 0x3B, G: 0x1B, B: 0x1B, A: 0xff}, {R: 0x20, G: 0x13, B: 0x14, A: 0xff}},
		{{R: 0x27, G: 0x2A, B: 0x4A, A: 0xff}, {R: 0x14, G: 0x15, B: 0x24, A: 0xff}},
		{{R: 0x33, G: 0x1D, B: 0x40, A: 0xff}, {R: 0x19, G: 0x12, B: 0x21, A: 0xff}},
	}
	return palettes[coverClass(key)][0], palettes[coverClass(key)][1]
}

// --- Drawing primitives ---

func fillRect(gtx layout.Context, r image.Rectangle, c color.NRGBA) {
	defer clip.Rect(r).Push(gtx.Ops).Pop()
	paint.Fill(gtx.Ops, c)
}

func fillRRect(gtx layout.Context, r image.Rectangle, radius int, c color.NRGBA) {
	defer clip.UniformRRect(r, radius).Push(gtx.Ops).Pop()
	paint.Fill(gtx.Ops, c)
}

func strokeRRect(gtx layout.Context, r image.Rectangle, radius int, width float32, c color.NRGBA) {
	path := clip.UniformRRect(r, radius).Path(gtx.Ops)
	defer clip.Stroke{Path: path, Width: width}.Op().Push(gtx.Ops).Pop()
	paint.Fill(gtx.Ops, c)
}

// gradientRRect fills a rounded rectangle with a vertical gradient.
func gradientRRect(gtx layout.Context, r image.Rectangle, radius int, top, bottom color.NRGBA) {
	defer clip.UniformRRect(r, radius).Push(gtx.Ops).Pop()
	op := paint.LinearGradientOp{
		Stop1:  f32.Pt(float32(r.Min.X), float32(r.Min.Y)),
		Color1: top,
		Stop2:  f32.Pt(float32(r.Min.X), float32(r.Max.Y)),
		Color2: bottom,
	}
	op.Add(gtx.Ops)
	paint.PaintOp{}.Add(gtx.Ops)
}

func shadowRRect(gtx layout.Context, r image.Rectangle, radius int, spread int, alpha uint8) {
	for i := 3; i >= 1; i-- {
		off := spread * i / 3
		rr := image.Rect(r.Min.X-off, r.Min.Y-off+2, r.Max.X+off, r.Max.Y+off+2)
		fillRRect(gtx, rr, radius+off, color.NRGBA{R: 0, G: 0, B: 0, A: uint8(int(alpha) / (i * 2))})
	}
}

// glassPanel draws a layered liquid-glass style rounded panel.
func glassPanel(gtx layout.Context, r image.Rectangle, radius int) {
	shadowRRect(gtx, r, radius, gtx.Dp(unit.Dp(7)), 110)
	// dense base so overlaid glass stays readable above busy content
	fillRRect(gtx, r, radius, colGlassBase)
	gradientRRect(gtx, r, radius, colGlassTop, colGlassBot)
	// top sheen
	sheen := image.Rect(r.Min.X+1, r.Min.Y+1, r.Max.X-1, r.Min.Y+maxInt(2, (r.Dy()/3)))
	defer clip.UniformRRect(r, radius).Push(gtx.Ops).Pop()
	g := paint.LinearGradientOp{
		Stop1:  f32.Pt(0, float32(sheen.Min.Y)),
		Color1: whiteA(0x14),
		Stop2:  f32.Pt(0, float32(sheen.Max.Y)),
		Color2: color.NRGBA{R: 255, G: 255, B: 0xFF, A: 0},
	}
	g.Add(gtx.Ops)
	paint.PaintOp{}.Add(gtx.Ops)
	// inner highlight and cool edge
	strokeRRect(gtx, image.Rect(r.Min.X, r.Min.Y, r.Max.X, r.Max.Y), radius, float32(maxInt(1, gtx.Dp(unit.Dp(1)))), colGlassHi)
	strokeRRect(gtx, image.Rect(r.Min.X+1, r.Min.Y+1, r.Max.X-1, r.Max.Y-1), radius, float32(maxInt(1, gtx.Dp(unit.Dp(1)))), colGlassEdge)
}

func maxInt(a, b int) int {
	if a > b {
		return a
	}
	return b
}

func minInt(a, b int) int {
	if a < b {
		return a
	}
	return b
}

func clampF(v, lo, hi float32) float32 {
	if v < lo {
		return lo
	}
	if v > hi {
		return hi
	}
	return v
}

// --- Text helpers ---

type textOptions struct {
	size       unit.Sp
	color      color.NRGBA
	heading    bool
	bold       bool
	align      text.Alignment
	maxLines   int
	truncate   bool
	lineHeight unit.Sp
	lineScale  float32
	wrapWords  bool
}

type textMeasureKey struct {
	txt        string
	width      int
	size       unit.Sp
	heading    bool
	bold       bool
	align      text.Alignment
	maxLines   int
	truncate   bool
	lineHeight unit.Sp
	lineScale  float32
	wrapWords  bool
	metric     unit.Metric
}

func (u *UI) drawText(gtx layout.Context, txt string, opt textOptions) layout.Dimensions {
	if opt.size == 0 {
		opt.size = 14
	}
	macro := op.Record(gtx.Ops)
	paint.ColorOp{Color: opt.color}.Add(gtx.Ops)
	material := macro.Stop()
	f := textFont(opt.bold)
	if opt.heading {
		f = headingFont(opt.bold)
	}
	lbl := widget.Label{
		Alignment:       opt.align,
		MaxLines:        opt.maxLines,
		LineHeight:      opt.lineHeight,
		LineHeightScale: opt.lineScale,
	}
	if opt.truncate {
		lbl.Truncator = "…"
		if lbl.MaxLines == 0 {
			lbl.MaxLines = 1
		}
	}
	if opt.wrapWords {
		lbl.WrapPolicy = text.WrapWords
	}
	return lbl.Layout(gtx, u.shaper, f, opt.size, txt, material)
}

// drawTextBox draws text constrained to width and returns dimensions.
// drawTextFlow paints text at (x, y) without a vertical clip, so descenders and
// large display glyphs are never cut off; it returns the measured text box.
func (u *UI) drawTextFlow(gtx layout.Context, x, y, maxW int, txt string, opt textOptions) layout.Dimensions {
	if maxW <= 10 {
		maxW = gtx.Constraints.Max.X
	}
	if maxW <= 10 {
		return layout.Dimensions{}
	}
	inner := gtx
	minX := 0
	if opt.align == text.Middle {
		minX = maxW
	}
	inner.Constraints = layout.Constraints{Min: image.Pt(minX, 0), Max: image.Pt(maxW, 1<<20)}
	tr := op.Offset(image.Pt(x, y)).Push(gtx.Ops)
	d := u.drawText(inner, txt, opt)
	tr.Pop()
	return d
}

func (u *UI) drawTextAt(gtx layout.Context, x, y int, txt string, opt textOptions) layout.Dimensions {
	trans := op.Offset(image.Pt(x, y)).Push(gtx.Ops)
	defer trans.Pop()
	return u.drawText(gtx, txt, opt)
}

func (u *UI) drawIcon(gtx layout.Context, name string, size int, colorName string) layout.Dimensions {
	e := u.images.icon(name, size, colorName)
	if e == nil {
		return layout.Dimensions{}
	}
	sz := e.size
	defer clip.Rect(image.Rectangle{Max: sz}).Push(gtx.Ops).Pop()
	e.op.Add(gtx.Ops)
	paint.PaintOp{}.Add(gtx.Ops)
	return layout.Dimensions{Size: sz}
}

func (u *UI) drawIconAt(gtx layout.Context, x, y int, name string, size int, colorName string) layout.Dimensions {
	trans := op.Offset(image.Pt(x, y)).Push(gtx.Ops)
	defer trans.Pop()
	return u.drawIcon(gtx, name, size, colorName)
}

func (u *UI) drawIconTint(gtx layout.Context, name string, size int, tint color.NRGBA) layout.Dimensions {
	e := u.images.iconTint(name, size, tint)
	if e == nil {
		return layout.Dimensions{}
	}
	sz := e.size
	defer clip.Rect(image.Rectangle{Max: sz}).Push(gtx.Ops).Pop()
	e.op.Add(gtx.Ops)
	paint.PaintOp{}.Add(gtx.Ops)
	return layout.Dimensions{Size: sz}
}

func (u *UI) drawIconTintAt(gtx layout.Context, x, y int, name string, size int, tint color.NRGBA) layout.Dimensions {
	tr := op.Offset(image.Pt(x, y)).Push(gtx.Ops)
	defer tr.Pop()
	return u.drawIconTint(gtx, name, size, tint)
}

func (u *UI) drawIconTintCentered(gtx layout.Context, r image.Rectangle, name string, size int, tint color.NRGBA) {
	e := u.images.iconTint(name, size, tint)
	if e == nil {
		return
	}
	sz := e.size
	x := r.Min.X + (r.Dx()-sz.X)/2
	y := r.Min.Y + (r.Dy()-sz.Y)/2
	u.drawIconTintAt(gtx, x, y, name, size, tint)
}

// drawStar draws a small filled five-point star (ratings).
func drawStar(gtx layout.Context, center image.Point, radius int, c color.NRGBA) {
	if radius <= 0 {
		return
	}
	var p clip.Path
	p.Begin(gtx.Ops)
	inner := float32(radius) * 0.42
	for i := 0; i < 10; i++ {
		ang := -math.Pi/2 + float64(i)*math.Pi/5
		r := float32(radius)
		if i%2 == 1 {
			r = inner
		}
		pt := f32.Pt(float32(center.X)+r*float32(math.Cos(ang)), float32(center.Y)+r*float32(math.Sin(ang)))
		if i == 0 {
			p.MoveTo(pt)
		} else {
			p.LineTo(pt)
		}
	}
	p.Close()
	paint.FillShape(gtx.Ops, c, clip.Outline{Path: p.End()}.Op())
}

// drawHeartFilled draws a solid heart for liked tracks.
func drawHeartFilled(gtx layout.Context, r image.Rectangle, c color.NRGBA) {
	if r.Dx() <= 0 || r.Dy() <= 0 {
		return
	}
	x := float32(r.Min.X)
	y := float32(r.Min.Y)
	w := float32(r.Dx())
	h := float32(r.Dy())
	pt := func(nx, ny float32) f32.Point {
		return f32.Pt(x+nx*w, y+ny*h)
	}
	var p clip.Path
	p.Begin(gtx.Ops)
	p.MoveTo(pt(0.5, 0.93))
	p.CubeTo(pt(0.12, 0.69), pt(0.02, 0.39), pt(0.18, 0.18))
	p.CubeTo(pt(0.30, 0.04), pt(0.46, 0.08), pt(0.5, 0.24))
	p.CubeTo(pt(0.54, 0.08), pt(0.70, 0.04), pt(0.82, 0.18))
	p.CubeTo(pt(0.98, 0.39), pt(0.88, 0.69), pt(0.5, 0.93))
	p.Close()
	paint.FillShape(gtx.Ops, c, clip.Outline{Path: p.End()}.Op())
}

func drawChevronDown(gtx layout.Context, r image.Rectangle, c color.NRGBA) {
	cx := (r.Min.X + r.Max.X) / 2
	cy := (r.Min.Y + r.Max.Y) / 2
	w := maxInt(3, r.Dx()/3)
	h := maxInt(2, r.Dy()/5)
	var p clip.Path
	p.Begin(gtx.Ops)
	p.MoveTo(f32.Pt(float32(cx-w), float32(cy-h/2)))
	p.LineTo(f32.Pt(float32(cx), float32(cy+h/2)))
	p.LineTo(f32.Pt(float32(cx+w), float32(cy-h/2)))
	defer clip.Stroke{Path: p.End(), Width: float32(maxInt(1, r.Dx()/8))}.Op().Push(gtx.Ops).Pop()
	paint.Fill(gtx.Ops, c)
}

// drawCloseX draws a crisp, rounded X for dismissing overlays such as Now
// Playing.
func drawCloseX(gtx layout.Context, r image.Rectangle, c color.NRGBA) {
	cx := float32(r.Min.X+r.Max.X) / 2
	cy := float32(r.Min.Y+r.Max.Y) / 2
	half := float32(minInt(r.Dx(), r.Dy())) * 0.17
	width := float32(maxInt(2, minInt(r.Dx(), r.Dy())/14))
	line := func(x1, y1, x2, y2 float32) {
		var p clip.Path
		p.Begin(gtx.Ops)
		p.MoveTo(f32.Pt(x1, y1))
		p.LineTo(f32.Pt(x2, y2))
		defer clip.Stroke{Path: p.End(), Width: width}.Op().Push(gtx.Ops).Pop()
		paint.Fill(gtx.Ops, c)
	}
	line(cx-half, cy-half, cx+half, cy+half)
	line(cx-half, cy+half, cx+half, cy-half)
	rad := int(math.Ceil(float64(width / 2)))
	for _, pt := range [][2]float32{
		{cx - half, cy - half}, {cx + half, cy - half},
		{cx - half, cy + half}, {cx + half, cy + half},
	} {
		x, y := int(pt[0]), int(pt[1])
		fillRRect(gtx, image.Rect(x-rad, y-rad, x+rad+1, y+rad+1), rad, c)
	}
}

func drawChevronUpDown(gtx layout.Context, r image.Rectangle, c color.NRGBA) {
	cx := (r.Min.X + r.Max.X) / 2
	cy := (r.Min.Y + r.Max.Y) / 2
	w := maxInt(3, r.Dx()/2)
	h := maxInt(2, r.Dy()/6)
	stroke := func(up bool) {
		var p clip.Path
		p.Begin(gtx.Ops)
		if up {
			p.MoveTo(f32.Pt(float32(cx-w), float32(cy-1)))
			p.LineTo(f32.Pt(float32(cx), float32(cy-1-h)))
			p.LineTo(f32.Pt(float32(cx+w), float32(cy-1)))
		} else {
			p.MoveTo(f32.Pt(float32(cx-w), float32(cy+1)))
			p.LineTo(f32.Pt(float32(cx), float32(cy+1+h)))
			p.LineTo(f32.Pt(float32(cx+w), float32(cy+1)))
		}
		p.End()
		var p2 clip.Path
		p2.Begin(gtx.Ops)
		if up {
			p2.MoveTo(f32.Pt(float32(cx-w), float32(cy-1)))
			p2.LineTo(f32.Pt(float32(cx), float32(cy-1-h)))
			p2.LineTo(f32.Pt(float32(cx+w), float32(cy-1)))
		} else {
			p2.MoveTo(f32.Pt(float32(cx-w), float32(cy+1)))
			p2.LineTo(f32.Pt(float32(cx), float32(cy+1+h)))
			p2.LineTo(f32.Pt(float32(cx+w), float32(cy+1)))
		}
		defer clip.Stroke{Path: p2.End(), Width: 1.5}.Op().Push(gtx.Ops).Pop()
		paint.Fill(gtx.Ops, c)
	}
	stroke(true)
	stroke(false)
}

func (u *UI) drawIconCentered(gtx layout.Context, r image.Rectangle, name string, size int, colorName string) {
	e := u.images.icon(name, size, colorName)
	if e == nil {
		return
	}
	sz := e.size
	x := r.Min.X + (r.Dx()-sz.X)/2
	y := r.Min.Y + (r.Dy()-sz.Y)/2
	u.drawIconAt(gtx, x, y, name, size, colorName)
}

// --- Layout helpers ---

func exact(gtx layout.Context, w, h int) layout.Context {
	gtx.Constraints = layout.Exact(image.Pt(w, h))
	return gtx
}

func minMax(gtx layout.Context, maxW, maxH int) layout.Context {
	gtx.Constraints.Min = image.Point{}
	gtx.Constraints.Max = image.Pt(maxW, maxH)
	return gtx
}

var flexChildrenPool = sync.Pool{
	New: func() any {
		s := make([]layout.FlexChild, 0, 8)
		return &s
	},
}

func flexLayout(gtx layout.Context, f layout.Flex, children []layout.Widget) layout.Dimensions {
	p := flexChildrenPool.Get().(*[]layout.FlexChild)
	s := (*p)[:0]
	for _, c := range children {
		s = append(s, layout.Rigid(c))
	}
	*p = s
	d := f.Layout(gtx, s...)
	for i := range s {
		s[i] = layout.FlexChild{}
	}
	s = s[:0]
	*p = s
	flexChildrenPool.Put(p)
	return d
}

func row(gtx layout.Context, gap int, children ...layout.Widget) layout.Dimensions {
	return flexLayout(gtx, layout.Flex{Axis: layout.Horizontal, Alignment: layout.Middle, Gap: gap}, children)
}

func col(gtx layout.Context, gap int, children ...layout.Widget) layout.Dimensions {
	return flexLayout(gtx, layout.Flex{Axis: layout.Vertical, Gap: gap}, children)
}

var coverHoverShade = color.NRGBA{R: 0, G: 0, B: 0, A: 0x52}

func (u *UI) paintCoverImage(gtx layout.Context, e *imageEntry, r image.Rectangle, radius, size int) {
	defer clip.UniformRRect(r, radius).Push(gtx.Ops).Pop()
	scale := f32.Affine2D{}.Scale(f32.Point{}, f32.Pt(float32(size)/float32(maxInt(1, e.size.X)), float32(size)/float32(maxInt(1, e.size.Y))))
	trans := op.Affine(scale).Push(gtx.Ops)
	e.op.Add(gtx.Ops)
	paint.PaintOp{}.Add(gtx.Ops)
	trans.Pop()
}

// drawCover draws a cover image or a gradient placeholder with initials.
func (u *UI) drawCover(gtx layout.Context, title, key, coverID string, size int, radius int) layout.Dimensions {
	return u.drawCoverState(gtx, title, key, coverID, size, radius, 0)
}

// drawCoverState draws a cover and, while hover progress is active, layers a
// cached light blur and a subtle darkening over it. The hover blur costs one
// cached copy per artwork path rather than recomputing per frame or per card.
func (u *UI) drawCoverState(gtx layout.Context, title, key, coverID string, size int, radius int, hover float32) layout.Dimensions {
	if size <= 0 {
		return layout.Dimensions{}
	}
	r := image.Rectangle{Max: image.Pt(size, size)}
	if coverID != "" {
		path := u.coverPathCached(coverID, size)
		if path != "" {
			if e := u.images.cover(path); e != nil {
				u.paintCoverImage(gtx, e, r, radius, size)
				if hover > 0.001 {
					if be := u.images.hoverBlurred(path); be != nil {
						var stack paint.OpacityStack
						if hover < 0.999 {
							stack = paint.PushOpacity(gtx.Ops, clampF(hover, 0, 1))
						}
						u.paintCoverImage(gtx, be, r, radius, size)
						if hover < 0.999 {
							stack.Pop()
						}
					}
					fillRRect(gtx, r, radius, fadeAlpha(coverHoverShade, hover))
				}
				// subtle inner edge
				strokeRRect(gtx, image.Rect(0, 0, size-1, size-1), radius, 1, whiteA(0x18))
				return layout.Dimensions{Size: image.Pt(size, size)}
			}
		}
	}
	top, bot := coverColors(key)
	gradientRRect(gtx, r, radius, top, bot)
	// soft highlight circle
	hl := image.Rect(size/4, size/6, size-size/4, size/2)
	fillRRect(gtx, hl, size/4, whiteA(0x0E))
	if hover > 0.001 {
		fillRRect(gtx, r, radius, fadeAlpha(coverHoverShade, hover))
	}
	strokeRRect(gtx, image.Rect(0, 0, size-1, size-1), radius, 1, whiteA(0x20))
	ini := initials(title)
	fontSize := unit.Sp(float64(size) * 0.26)
	if len([]rune(ini)) == 1 {
		fontSize = unit.Sp(float64(size) * 0.32)
	}
	gtx2 := gtx
	gtx2.Constraints = layout.Exact(image.Pt(size, size))
	// center text
	var d layout.Dimensions
	layout.Center.Layout(gtx2, func(gtx layout.Context) layout.Dimensions {
		d = u.drawText(gtx, ini, textOptions{size: fontSize, color: whiteA(0xCC), heading: true, bold: true})
		return d
	})
	return layout.Dimensions{Size: image.Pt(size, size)}
}

func (u *UI) coverPathCached(coverID string, size int) string {
	key := fmt.Sprintf("%s|%d", coverID, size)
	now := time.Now()
	u.coverCacheMu.Lock()
	if u.coverCache == nil {
		u.coverCache = newLRU[string, *coverCacheState](512)
	}
	if st, ok := u.coverCache.get(key); ok {
		if st.loaded {
			u.coverCacheMu.Unlock()
			return st.path
		}
		if now.Sub(st.checkedAt) < 250*time.Millisecond {
			u.coverCacheMu.Unlock()
			return ""
		}
	}
	u.coverCacheMu.Unlock()
	path := u.core.CoverPath(coverID, size)
	u.coverCacheMu.Lock()
	if u.coverCache == nil {
		u.coverCache = newLRU[string, *coverCacheState](512)
	}
	st, ok := u.coverCache.get(key)
	if !ok {
		st = &coverCacheState{}
		u.coverCache.put(key, st)
	}
	st.checkedAt = now
	if path != "" {
		st.path = path
		st.loaded = true
	}
	u.coverCacheMu.Unlock()
	return path
}

// --- Aurora background ---

type auroraState struct {
	mu         sync.Mutex
	hue        float64
	frames     []paint.ImageOp
	startedAt  time.Time
	generating bool
}

const (
	glowW          = 64
	glowH          = 32
	glowFrameCount = 48
)

func dayHueAt(t time.Time) float64 {
	anchors := [][2]float64{
		{0, 0.74}, {5, 0.80}, {7, 0.96}, {10, 1.06},
		{14, 1.04}, {18, 1.01}, {20.5, 0.93}, {23, 0.78}, {24, 0.74},
	}
	hour := float64(t.Hour()) + float64(t.Minute())/60
	for i := 1; i < len(anchors); i++ {
		if hour < anchors[i][0] {
			from, to := anchors[i-1], anchors[i]
			x := (hour - from[0]) / (to[0] - from[0])
			eased := x * x * (3 - 2*x)
			hue := from[1] + (to[1]-from[1])*eased
			return hue - math.Floor(hue)
		}
	}
	return anchors[0][1]
}

func hsvToColor(h, s, v, a float64) color.NRGBA {
	h = math.Mod(h, 1)
	if h < 0 {
		h += 1
	}
	h *= 360
	c := v * s
	x := c * (1 - math.Abs(math.Mod(h/60, 2)-1))
	m := v - c
	var r, g, b float64
	switch {
	case h < 60:
		r, g, b = c, x, 0
	case h < 120:
		r, g, b = x, c, 0
	case h < 180:
		r, g, b = 0, c, x
	case h < 240:
		r, g, b = 0, x, c
	case h < 300:
		r, g, b = x, 0, c
	default:
		r, g, b = c, 0, x
	}
	return color.NRGBA{
		R: uint8(clamp01(r+m) * 255),
		G: uint8(clamp01(g+m) * 255),
		B: uint8(clamp01(b+m) * 255),
		A: uint8(clamp01(a) * 255),
	}
}

// glowTone matches the Swift GlowField mesh: three hues travel across the top row,
// fading through a half-strength middle row to a transparent bottom.
func glowTone(slot, strength, phase, hue float64) [4]float64 {
	spread := 0.11
	turned := hue + spread*math.Sin(phase+slot*2*math.Pi/3)
	turned -= math.Floor(turned)
	k := int(slot)
	breath := 0.045 * math.Sin(float64(k%3+1)*phase+slot*2.1)
	c := hsvToColor(turned, 0.60, 0.42+breath, strength*0.95)
	return [4]float64{float64(c.R) / 255, float64(c.G) / 255, float64(c.B) / 255, float64(c.A) / 255}
}

func mix4(a, b [4]float64, t float64) [4]float64 {
	return [4]float64{
		a[0] + (b[0]-a[0])*t,
		a[1] + (b[1]-a[1])*t,
		a[2] + (b[2]-a[2])*t,
		a[3] + (b[3]-a[3])*t,
	}
}

func mixRow(a, b, c [4]float64, x float64) [4]float64 {
	if x < 0.5 {
		return mix4(a, b, x*2)
	}
	return mix4(b, c, (x-0.5)*2)
}

func glowFrame(phase, hue float64) *image.NRGBA {
	img := image.NewNRGBA(image.Rect(0, 0, glowW, glowH))
	var top, mid [3][4]float64
	for i := 0; i < 3; i++ {
		top[i] = glowTone(float64(i), 1, phase, hue)
		mid[i] = glowTone(float64(i)+1.5, 0.5, phase, hue)
	}
	zero := [4]float64{}
	for y := 0; y < glowH; y++ {
		ny := float64(y) / float64(glowH-1)
		// Gentle breathing of the colour field across x.
		shift := 0.06 * math.Sin(phase+ny*3.0)
		for x := 0; x < glowW; x++ {
			nx := float64(x) / float64(glowW-1)
			sx := clamp01f(nx + shift)
			tRow := mixRow(top[0], top[1], top[2], sx)
			mRow := mixRow(mid[0], mid[1], mid[2], sx)
			var c [4]float64
			if ny < 0.5 {
				c = mix4(tRow, mRow, ny*2)
			} else {
				c = mix4(mRow, zero, (ny-0.5)*2)
			}
			// Bake the glow over the canvas as an opaque pixel. Crossfading opaque
			// frames is a true linear interpolation; crossfading translucent ones
			// modulated total alpha on every frame boundary and read as flicker.
			const canvas = 0x12
			dstLin := srgbToLinear(float64(canvas) / 255)
			a := clamp01(c[3])
			lin := [3]float64{
				srgbToLinear(clamp01(c[0]))*a + dstLin*(1-a),
				srgbToLinear(clamp01(c[1]))*a + dstLin*(1-a),
				srgbToLinear(clamp01(c[2]))*a + dstLin*(1-a),
			}
			img.SetNRGBA(x, y, color.NRGBA{
				R: uint8(clamp01(linearToSRGB(lin[0])) * 255),
				G: uint8(clamp01(linearToSRGB(lin[1])) * 255),
				B: uint8(clamp01(linearToSRGB(lin[2])) * 255),
				A: 255,
			})
		}
	}
	return img
}

func clamp01f(v float64) float64 {
	if v < 0 {
		return 0
	}
	if v > 1 {
		return 1
	}
	return v
}

func (u *UI) ensureAurora(snap appcore.Snapshot) *auroraState {
	hue := dayHueAt(time.Now())
	if u.aurora == nil {
		u.aurora = &auroraState{startedAt: time.Now(), hue: hue}
	}
	st := u.aurora
	st.mu.Lock()
	if len(st.frames) > 0 && math.Abs(st.hue-hue) < 0.012 {
		st.mu.Unlock()
		return st
	}
	if st.generating {
		st.mu.Unlock()
		return st
	}
	st.generating = true
	st.mu.Unlock()
	go func() {
		frames := make([]paint.ImageOp, 0, glowFrameCount)
		for i := 0; i < glowFrameCount; i++ {
			phase := float64(i) / glowFrameCount * 2 * math.Pi
			frames = append(frames, paint.NewImageOp(glowFrame(phase, hue)))
		}
		st.mu.Lock()
		st.frames = frames
		st.hue = hue
		st.generating = false
		st.mu.Unlock()
		u.requestRedraw()
	}()
	return st
}

// auroraFramePhase maps an elapsed time to the two surrounding glow frames.
// Frame timestamps can be slightly behind a wall-clock start time (observed on
// Windows), so negative or NaN elapsed values are clamped to frame zero instead
// of producing a negative modulo index.
func auroraFramePhase(elapsed, cycle float64, count int) (i0, i1 int, frac float32) {
	if count <= 0 {
		return 0, 0, 0
	}
	if math.IsNaN(elapsed) || elapsed < 0 {
		elapsed = 0
	}
	if cycle <= 0 {
		cycle = 1
	}
	phase := math.Mod(elapsed, cycle) / cycle * float64(count)
	if phase < 0 || math.IsNaN(phase) {
		phase = 0
	}
	i0 = int(phase) % count
	if i0 < 0 {
		i0 = 0
	}
	i1 = (i0 + 1) % count
	frac = float32(phase - math.Floor(phase))
	if frac < 0 || frac > 1 {
		frac = 0
	}
	return i0, i1, frac
}

func (u *UI) drawGlow(gtx layout.Context, snap appcore.Snapshot, w, h int) {
	if lightThemeActive {
		return
	}
	st := u.ensureAurora(snap)
	st.mu.Lock()
	frames := st.frames
	startedAt := st.startedAt
	st.mu.Unlock()
	if len(frames) < 2 {
		return
	}
	glowHpx := gtx.Dp(unit.Dp(420))
	if glowHpx > h {
		glowHpx = h
	}
	if glowHpx <= 0 {
		return
	}
	cycle := 18.0
	elapsed := gtx.Now.Sub(startedAt).Seconds()
	i0, i1, frac := auroraFramePhase(elapsed, cycle, len(frames))
	drawFrame := func(fr paint.ImageOp, alpha float32) {
		if alpha <= 0.001 {
			return
		}
		if alpha < 0.999 {
			stack := paint.PushOpacity(gtx.Ops, alpha)
			defer stack.Pop()
		}
		defer clip.Rect(image.Rect(0, 0, w, glowHpx)).Push(gtx.Ops).Pop()
		scale := f32.Affine2D{}.Scale(f32.Point{}, f32.Pt(float32(w)/glowW, float32(glowHpx)/glowH))
		trans := op.Affine(scale).Push(gtx.Ops)
		fr.Add(gtx.Ops)
		paint.PaintOp{}.Add(gtx.Ops)
		trans.Pop()
	}
	drawFrame(frames[i0], 1.0)
	drawFrame(frames[i1], frac)
}

func gridFade(y, h int) float64 {
	if h <= 0 {
		return 1
	}
	t := float64(y) / float64(h)
	if t <= 0.5 {
		return 1 - 0.6*(t/0.5)
	}
	if t >= 1 {
		return 0
	}
	return 0.4 * (1 - (t-0.5)/0.5)
}

type gridCacheState struct {
	valid      bool
	w, h, cell int
	fine, firm color.NRGBA
	op         paint.ImageOp
}

func premultipliedSRGB(c color.NRGBA) color.RGBA {
	if c.A == 0 {
		return color.RGBA{}
	}
	a := float64(c.A) / 255
	conv := func(v uint8) uint8 {
		lin := srgbToLinear(float64(v)/255) * a
		return uint8(clamp01(linearToSRGB(lin))*255 + 0.5)
	}
	return color.RGBA{R: conv(c.R), G: conv(c.G), B: conv(c.B), A: c.A}
}

func buildGridImage(w, h, cell int, fine, firm color.NRGBA) *image.RGBA {
	img := image.NewRGBA(image.Rect(0, 0, w, h))
	fc := premultipliedSRGB(fine)
	fm := premultipliedSRGB(firm)
	const major = 5
	for y := 0; y < h; y++ {
		yLine := y%cell == 0
		yMajor := (y/cell)%major == 0
		row := img.Pix[y*img.Stride:]
		for x := 0; x < w; x++ {
			xLine := x%cell == 0
			if !xLine && !yLine {
				continue
			}
			xMajor := (x/cell)%major == 0
			c := fc
			if (yLine && yMajor) || (xLine && xMajor) {
				c = fm
			}
			off := x * 4
			row[off] = c.R
			row[off+1] = c.G
			row[off+2] = c.B
			row[off+3] = c.A
		}
	}
	return img
}

func (u *UI) drawGrid(gtx layout.Context, w, h int) {
	cell := gtx.Dp(unit.Dp(16))
	if cell <= 0 || w <= 0 || h <= 0 {
		return
	}
	fine := colGridFine
	firm := colGridFirm
	gc := &u.gridCache
	if !gc.valid || gc.w != w || gc.h != h || gc.cell != cell || gc.fine != fine || gc.firm != firm {
		gc.op = paint.NewImageOp(buildGridImage(w, h, cell, fine, firm))
		gc.op.Filter = paint.FilterNearest
		gc.w, gc.h, gc.cell = w, h, cell
		gc.fine, gc.firm = fine, firm
		gc.valid = true
	}
	gc.op.Add(gtx.Ops)
	paint.PaintOp{}.Add(gtx.Ops)
}

func (u *UI) snapshotCoverID(snap appcore.Snapshot) string {
	if snap.Route.Name != "detail" {
		return ""
	}
	switch snap.Detail.Kind {
	case "album":
		if snap.Detail.Album != nil {
			if snap.Detail.Album.CoverArt != "" {
				return snap.Detail.Album.CoverArt
			}
			return snap.Detail.Album.ID
		}
	case "playlist":
		if snap.Detail.Playlist != nil {
			if snap.Detail.Playlist.CoverArt != "" {
				return snap.Detail.Playlist.CoverArt
			}
			return snap.Detail.Playlist.ID
		}
	case "artist":
		if snap.Detail.Artist != nil {
			return snap.Detail.Artist.CoverArt
		}
	}
	return ""
}

func dominantTone(src *image.RGBA) (color.NRGBA, bool) {
	if src == nil {
		return color.NRGBA{}, false
	}
	b := src.Bounds()
	if b.Dx() <= 0 || b.Dy() <= 0 {
		return color.NRGBA{}, false
	}
	const n = 24
	var weights [12]float64
	var sums [12][3]float64
	var total [3]float64
	count := 0
	for sy := 0; sy < n; sy++ {
		y := b.Min.Y + sy*b.Dy()/n
		for sx := 0; sx < n; sx++ {
			x := b.Min.X + sx*b.Dx()/n
			c := src.RGBAAt(x, y)
			r := float64(c.R) / 255
			g := float64(c.G) / 255
			bl := float64(c.B) / 255
			total[0] += r
			total[1] += g
			total[2] += bl
			count++
			h, s, v := rgbToHSVFloat(r, g, bl)
			if s <= 0.2 || v <= 0.15 {
				continue
			}
			bin := int(h * 12)
			if bin > 11 {
				bin = 11
			}
			if bin < 0 {
				bin = 0
			}
			w := s * v
			weights[bin] += w
			sums[bin][0] += r * w
			sums[bin][1] += g * w
			sums[bin][2] += bl * w
		}
	}
	if count == 0 {
		return color.NRGBA{}, false
	}
	best := 0
	for i := 1; i < 12; i++ {
		if weights[i] > weights[best] {
			best = i
		}
	}
	var r, g, bl float64
	if weights[best] <= float64(count)*0.03 {
		r = total[0] / float64(count)
		g = total[1] / float64(count)
		bl = total[2] / float64(count)
	} else {
		r = sums[best][0] / weights[best]
		g = sums[best][1] / weights[best]
		bl = sums[best][2] / weights[best]
	}
	h, s, _ := rgbToHSVFloat(r, g, bl)
	neutral := s < 0.12
	if neutral {
		// keep grey
		return hsvToColor(0, s, 0.38, 1), true
	}
	sat := math.Min(0.75, math.Max(0.4, s))
	return hsvToColor(h, sat, 0.38, 1), true
}

func rgbToHSVFloat(r, g, b float64) (float64, float64, float64) {
	maxV := math.Max(r, math.Max(g, b))
	minV := math.Min(r, math.Min(g, b))
	delta := maxV - minV
	v := maxV
	s := 0.0
	if maxV > 0 {
		s = delta / maxV
	}
	h := 0.0
	if delta > 0 {
		switch maxV {
		case r:
			h = 60 * math.Mod((g-b)/delta, 6)
		case g:
			h = 60 * ((b-r)/delta + 2)
		default:
			h = 60 * ((r-g)/delta + 4)
		}
	}
	if h < 0 {
		h += 360
	}
	return h / 360, s, v
}

func (u *UI) tintForCover(coverID string) (color.NRGBA, bool) {
	if coverID == "" {
		return color.NRGBA{}, false
	}
	u.coverCacheMu.Lock()
	if u.tintCache == nil {
		u.tintCache = newLRU[string, color.NRGBA](256)
	}
	if c, ok := u.tintCache.get(coverID); ok {
		u.coverCacheMu.Unlock()
		return c, true
	}
	u.coverCacheMu.Unlock()
	path := u.core.CoverPath(coverID, 340)
	if path == "" {
		path = u.core.CoverPath(coverID, 320)
	}
	if path == "" {
		return color.NRGBA{}, false
	}
	entry := u.images.cover(path)
	if entry == nil || entry.rgba == nil {
		return color.NRGBA{}, false
	}
	if u.images.async {
		u.coverCacheMu.Lock()
		if u.tintPending == nil {
			u.tintPending = map[string]bool{}
		}
		if u.tintPending[coverID] {
			u.coverCacheMu.Unlock()
			return color.NRGBA{}, false
		}
		u.tintPending[coverID] = true
		u.coverCacheMu.Unlock()
		rgba := entry.rgba
		go func() {
			tint, ok := dominantTone(rgba)
			u.coverCacheMu.Lock()
			if ok {
				if u.tintCache == nil {
					u.tintCache = newLRU[string, color.NRGBA](256)
				}
				u.tintCache.put(coverID, tint)
			}
			delete(u.tintPending, coverID)
			u.coverCacheMu.Unlock()
			if ok {
				u.requestRedraw()
			}
		}()
		return color.NRGBA{}, false
	}
	tint, ok := dominantTone(entry.rgba)
	if !ok {
		return color.NRGBA{}, false
	}
	u.coverCacheMu.Lock()
	if u.tintCache == nil {
		u.tintCache = newLRU[string, color.NRGBA](256)
	}
	u.tintCache.put(coverID, tint)
	u.coverCacheMu.Unlock()
	return tint, true
}

func (u *UI) drawTintCanvas(gtx layout.Context, w, h int, tint color.NRGBA) {
	tintH := gtx.Dp(unit.Dp(640))
	if tintH > h {
		tintH = h
	}
	if tintH <= 0 {
		return
	}
	mid := tintH * 45 / 100
	// top half: opaque -> 55%
	func() {
		defer clip.Rect(image.Rect(0, 0, w, mid)).Push(gtx.Ops).Pop()
		c1 := tint
		c2 := tint
		c2.A = uint8(float64(c1.A) * 0.55)
		g := paint.LinearGradientOp{
			Stop1:  f32.Pt(0, 0),
			Color1: c1,
			Stop2:  f32.Pt(0, float32(mid)),
			Color2: c2,
		}
		g.Add(gtx.Ops)
		paint.PaintOp{}.Add(gtx.Ops)
	}()
	// lower half: 55% -> transparent
	func() {
		defer clip.Rect(image.Rect(0, mid, w, tintH)).Push(gtx.Ops).Pop()
		c1 := tint
		c1.A = uint8(float64(tint.A) * 0.55)
		c2 := tint
		c2.A = 0
		g := paint.LinearGradientOp{
			Stop1:  f32.Pt(0, float32(mid)),
			Color1: c1,
			Stop2:  f32.Pt(0, float32(tintH)),
			Color2: c2,
		}
		g.Add(gtx.Ops)
		paint.PaintOp{}.Add(gtx.Ops)
	}()
}

func (u *UI) drawBackground(gtx layout.Context, snap appcore.Snapshot, deep bool) {
	w := gtx.Constraints.Max.X
	h := gtx.Constraints.Max.Y
	if deep {
		paint.Fill(gtx.Ops, colBaseDeep)
	} else {
		paint.Fill(gtx.Ops, colBase)
	}
	// Album / playlist detail opens in the light of its cover art.
	if coverID := u.snapshotCoverID(snap); coverID != "" {
		if tint, ok := u.tintForCover(coverID); ok {
			u.drawTintCanvas(gtx, w, h, tint)
		} else {
			u.drawGlow(gtx, snap, w, h)
		}
	} else {
		u.drawGlow(gtx, snap, w, h)
	}
	u.drawGrid(gtx, w, h)
}

func paintImageSized(gtx layout.Context, e *imageEntry, r image.Rectangle) {
	if e == nil {
		return
	}
	defer clip.Rect(r).Push(gtx.Ops).Pop()
	scale := f32.Affine2D{}.Scale(f32.Point{}, f32.Pt(float32(r.Dx())/float32(maxInt(1, e.size.X)), float32(r.Dy())/float32(maxInt(1, e.size.Y))))
	trans := op.Affine(scale).Push(gtx.Ops)
	e.op.Add(gtx.Ops)
	paint.PaintOp{}.Add(gtx.Ops)
	trans.Pop()
}

// helper to silence unused import in some build tags
var _ = widget.Editor{}
