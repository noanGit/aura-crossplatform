package appcore

import (
	"github.com/noanGit/aura-crossplatform/linux/internal/config"
)

func (a *App) applyEQLocked() {
	if a.Cfg == nil {
		return
	}
	cfg := a.Cfg.View()
	gains := config.EQPresetBands(cfg.EQPreset, cfg.EQCustomBands)
	slice := gains[:]
	if a.player != nil {
		a.player.SetEqualizer(slice)
	}
	if a.crossPlayer != nil {
		a.crossPlayer.SetEqualizer(slice)
	}
}

// SetEQPreset selects one of the equalizer presets (Flat, Rock, Custom, ...).
func (a *App) SetEQPreset(preset string) {
	preset = config.NormalizeEQPreset(preset)
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.Cfg != nil {
		_ = a.Cfg.Update(func(cfg *config.Config) { cfg.EQPreset = preset })
	}
	a.applyEQLocked()
}

// PreviewEQBand applies a band change live while dragging without writing
// config.json on every pointer event. Call CommitEQ when the drag ends.
func (a *App) PreviewEQBand(index int, gain float64) {
	if index < 0 || index >= config.EqualizerBandCount {
		return
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.Cfg == nil {
		return
	}
	cfg := a.Cfg.View()
	bands := config.EQPresetBands(cfg.EQPreset, cfg.EQCustomBands)
	bands[index] = config.NormalizeEQGain(gain)
	custom := make([]float64, config.EqualizerBandCount)
	copy(custom, bands[:])
	a.Cfg.UpdateMemory(func(c *config.Config) {
		c.EQPreset = config.EqualizerCustomPreset
		c.EQCustomBands = custom
	})
	a.applyEQLocked()
}

// CommitEQ persists the current in-memory equalizer settings to config.json.
func (a *App) CommitEQ() {
	if a.Cfg == nil {
		return
	}
	_ = a.Cfg.Update(func(*config.Config) {})
}
