package gioapp

import (
	"sync"
	"time"

	"gioui.org/gpu"
)

// debugPlatformSample holds one snapshot of system resource usage shown by
// the --debug overlay. OK flags distinguish "not available" from a real zero.
type debugPlatformSample struct {
	GPULoad   float64
	GPULoadOK bool
	VRAMUsed  uint64
	VRAMTotal uint64
	VRAMOK    bool
	RAMBytes  uint64
	RAMOK     bool
}

type debugPlatformSampler interface {
	sample() debugPlatformSample
	close()
}

const debugSampleInterval = time.Second

type debugSampler struct {
	platform debugPlatformSampler

	mu    sync.RWMutex
	stats debugPlatformSample

	stop     chan struct{}
	stopOnce sync.Once
	wg       sync.WaitGroup
}

func newDebugSampler() *debugSampler {
	s := &debugSampler{
		platform: newPlatformDebugSampler(),
		stop:     make(chan struct{}),
	}
	s.wg.Add(1)
	go func() {
		defer s.wg.Done()
		s.collect()
		ticker := time.NewTicker(debugSampleInterval)
		defer ticker.Stop()
		for {
			select {
			case <-s.stop:
				return
			case <-ticker.C:
				s.collect()
			}
		}
	}()
	return s
}

func (s *debugSampler) collect() {
	if s.platform == nil {
		return
	}
	stats := s.platform.sample()
	if !stats.VRAMOK {
		// Fall back to Gio's own Vulkan allocation accounting for app-only VRAM.
		if used, ok := gpu.MemoryUsage(); ok {
			stats.VRAMUsed = used
			stats.VRAMTotal = 0
			stats.VRAMOK = true
		}
	}
	s.mu.Lock()
	s.stats = stats
	s.mu.Unlock()
}

func (s *debugSampler) snapshot() debugPlatformSample {
	if s == nil {
		return debugPlatformSample{}
	}
	s.mu.RLock()
	stats := s.stats
	s.mu.RUnlock()
	return stats
}

func (s *debugSampler) Close() {
	if s == nil {
		return
	}
	s.stopOnce.Do(func() {
		close(s.stop)
		s.wg.Wait()
		if s.platform != nil {
			s.platform.close()
		}
	})
}

func debugFlagEnabled(args []string) bool {
	for _, arg := range args {
		switch arg {
		case "--debug", "-debug":
			return true
		}
	}
	return false
}
