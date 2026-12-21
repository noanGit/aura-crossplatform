package gioapp

import (
	"bytes"
	"image"
	"image/color"
	"image/png"
	"os"
	"path/filepath"
	"testing"

	"github.com/noanGit/aura-crossplatform/linux/internal/appcore"
)

func TestPageWindowBounds(t *testing.T) {
	cases := []struct {
		total, perPage, page int
		first, last          int
	}{
		{144, 6, 0, 0, 1},
		{144, 6, 5, 4, 6},
		{144, 6, 23, 22, 23},
		{5, 6, 0, 0, 0},
		{0, 6, 0, 0, -1},
	}
	for _, tc := range cases {
		first, last := pageWindowBounds(tc.total, tc.perPage, tc.page)
		if first != tc.first || last != tc.last {
			t.Fatalf("bounds(%d,%d,%d) = (%d,%d), want (%d,%d)",
				tc.total, tc.perPage, tc.page, first, last, tc.first, tc.last)
		}
	}
}

func writeTestCoverFiles(t *testing.T, dir string, n int) {
	t.Helper()
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	img := image.NewNRGBA(image.Rect(0, 0, 2, 2))
	for y := 0; y < 2; y++ {
		for x := 0; x < 2; x++ {
			img.SetNRGBA(x, y, color.NRGBA{R: 80, G: 120, B: 200, A: 255})
		}
	}
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		t.Fatal(err)
	}
	data := buf.Bytes()
	for i := 0; i < n; i++ {
		id := "cover" + itoaTest(i)
		name := appcore.CoverFileName(id, 100)
		if err := os.WriteFile(filepath.Join(dir, name), data, 0o600); err != nil {
			t.Fatal(err)
		}
	}
}

func itoaTest(n int) string {
	if n == 0 {
		return "0"
	}
	var b [20]byte
	i := len(b)
	for n > 0 {
		i--
		b[i] = byte('0' + n%10)
		n /= 10
	}
	return string(b[i:])
}

func TestHomeShelfKeepsThreePageCoverWindow(t *testing.T) {
	u, core := newTrackInfoTestUI(t)
	// Synchronous decoding makes cache eviction directly observable.
	u.images.async = false
	coverDir := core.Snapshot().Paths.CoverDir
	const perPage = 6
	const total = 24
	writeTestCoverFiles(t, coverDir, total)
	idAt := func(i int) string { return "cover" + itoaTest(i) }
	key := "home:favSongs"
	u.frameID = 1
	u.applyPageCoverWindow(key, total, perPage, 0, 100, idAt)
	win := u.pageWindows[key]
	if win == nil || len(win.ids) != 12 || len(win.paths) != 12 {
		t.Fatalf("page 0 window = %#v", win)
	}
	u.frameID++
	u.applyPageCoverWindow(key, total, perPage, 2, 100, idAt)
	win = u.pageWindows[key]
	if len(win.ids) != 18 || len(win.paths) != 18 {
		t.Fatalf("page 2 window ids=%d paths=%d, want 18", len(win.ids), len(win.paths))
	}
	// Page 0 is now outside [1,2,3] and must have been evicted from memory.
	oldPath := filepath.Join(coverDir, appcore.CoverFileName("cover0", 100))
	if _, ok := u.images.images.get(oldPath); ok {
		t.Fatal("cover outside the three-page window stayed cached")
	}
	keepPath := filepath.Join(coverDir, appcore.CoverFileName("cover6", 100))
	if _, ok := u.images.images.get(keepPath); !ok {
		t.Fatal("cover inside the three-page window was evicted")
	}
}
