package appcore

import (
	"strconv"
	"time"

	"github.com/noanGit/aura-crossplatform/linux/internal/discover"
)

func (a *App) mixesSeedLocked() string {
	seed := a.server.ID
	if seed == "" {
		seed = "aura"
	}
	if a.mixesNonce > 0 {
		seed += ":" + strconv.FormatInt(a.mixesNonce, 10)
	}
	return seed
}

func (a *App) generateMixesLocked() {
	mp := a.Cfg.View().MixPreferences
	disabledMoods := make([]string, 0, 4)
	if !mp.MoodChill {
		disabledMoods = append(disabledMoods, "chill")
	}
	if !mp.MoodFocus {
		disabledMoods = append(disabledMoods, "focus")
	}
	if !mp.MoodFeelGood {
		disabledMoods = append(disabledMoods, "feel_good")
	}
	if !mp.MoodEnergy {
		disabledMoods = append(disabledMoods, "energy")
	}
	prefs := discover.Preferences{
		EnabledTime:      mp.TimeOfDay,
		EnabledMood:      mp.MoodChill || mp.MoodFocus || mp.MoodFeelGood || mp.MoodEnergy,
		EnabledGenre:     mp.GenreMixes,
		EnabledDiscovery: mp.Discover,
		ManualGenres:     append([]string(nil), mp.Genres...),
		ExcludedGenres:   append([]string(nil), mp.ExcludedGenres...),
		DisabledMoods:    disabledMoods,
		Size:             mp.Length,
	}
	input := discover.Input{
		Songs:          a.librarySongs,
		Preferences:    prefs,
		Now:            time.Now(),
		Seed:           a.mixesSeedLocked(),
		NewestAlbums:   a.home.Newest,
		RecentAlbums:   a.home.Recent,
		FrequentAlbums: a.home.Frequent,
	}
	a.mixes = discover.Generate(input)
	a.mixesReady = true
}

// RegenerateMixes produces a fresh deterministic variation of the Made For You
// mixes from the current in-memory library.
func (a *App) RegenerateMixes() {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.mixesNonce++
	a.mixesReady = false
	if a.route.Name != "made" {
		return
	}
	if a.songsLoaded {
		a.generateMixesLocked()
	}
}
