//go:build linux

package gioapp

import (
	"bufio"
	"context"
	"io"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"sync"
	"time"
)

type linuxDebugSampler struct {
	pageSize uint64

	pmonCancel   context.CancelFunc
	pmonDone     chan struct{}
	pmonMu       sync.RWMutex
	pmonLoad     float64
	pmonOK       bool
	pmonEverSeen bool
	pmonUpdated  time.Time

	fdPrev   map[string]uint64
	fdPrevAt time.Time
}

func newPlatformDebugSampler() debugPlatformSampler {
	s := &linuxDebugSampler{pageSize: uint64(os.Getpagesize())}
	if path, err := exec.LookPath("nvidia-smi"); err == nil {
		s.startNvidiaPMon(path)
	}
	return s
}

func (s *linuxDebugSampler) startNvidiaPMon(path string) {
	ctx, cancel := context.WithCancel(context.Background())
	cmd := exec.CommandContext(ctx, path, "pmon", "-d", "1")
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		cancel()
		return
	}
	if err := cmd.Start(); err != nil {
		cancel()
		return
	}
	s.pmonCancel = cancel
	s.pmonDone = make(chan struct{})
	go func() {
		defer close(s.pmonDone)
		defer cmd.Wait()
		s.readNvidiaPMon(stdout, strconv.Itoa(os.Getpid()))
	}()
}

func (s *linuxDebugSampler) readNvidiaPMon(r io.Reader, pid string) {
	scanner := bufio.NewScanner(r)
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		fields := strings.Fields(line)
		if len(fields) < 5 || fields[1] != pid {
			continue
		}
		val := 0.0
		if fields[3] != "-" {
			parsed, err := strconv.ParseFloat(fields[3], 64)
			if err != nil {
				continue
			}
			val = parsed
		}
		if val < 0 {
			val = 0
		} else if val > 100 {
			val = 100
		}
		s.pmonMu.Lock()
		s.pmonLoad = val
		s.pmonOK = true
		s.pmonEverSeen = true
		s.pmonUpdated = time.Now()
		s.pmonMu.Unlock()
	}
}

func (s *linuxDebugSampler) pmonSample(now time.Time) (float64, bool) {
	s.pmonMu.RLock()
	defer s.pmonMu.RUnlock()
	if !s.pmonOK || !s.pmonEverSeen {
		return 0, false
	}
	// pmon emits rows once per second. If our process disappears from the
	// list (for example while minimizing/idling), report 0 rather than a stale
	// previous value.
	if now.Sub(s.pmonUpdated) > 3*time.Second {
		return 0, true
	}
	return s.pmonLoad, true
}

func (s *linuxDebugSampler) sample() debugPlatformSample {
	var out debugPlatformSample
	if rss, ok := linuxProcessRSS(s.pageSize); ok {
		out.RAMBytes = rss
		out.RAMOK = true
	}
	now := time.Now()
	if load, ok := s.pmonSample(now); ok {
		out.GPULoad = load
		out.GPULoadOK = true
	}
	engines, vramBytes, hasEngines, hasVRAM := readDRMfdinfo()
	if hasVRAM {
		out.VRAMUsed = vramBytes
		out.VRAMTotal = 0
		out.VRAMOK = true
	}
	if !out.GPULoadOK && hasEngines {
		if elapsed := now.Sub(s.fdPrevAt).Seconds(); s.fdPrev != nil && elapsed >= 0.05 {
			maxFrac := 0.0
			for name, cur := range engines {
				prev := s.fdPrev[name]
				if cur < prev {
					continue
				}
				frac := float64(cur-prev) / (elapsed * 1e9)
				if frac > maxFrac {
					maxFrac = frac
				}
			}
			if maxFrac > 1 {
				maxFrac = 1
			}
			out.GPULoad = maxFrac * 100
			out.GPULoadOK = true
		} else {
			out.GPULoad = 0
			out.GPULoadOK = true
		}
	}
	if hasEngines {
		s.fdPrev = engines
		s.fdPrevAt = now
	} else {
		s.fdPrev = nil
		s.fdPrevAt = time.Time{}
	}
	return out
}

func (s *linuxDebugSampler) close() {
	if s.pmonCancel != nil {
		s.pmonCancel()
	}
	if s.pmonDone != nil {
		<-s.pmonDone
	}
}

func linuxProcessRSS(pageSize uint64) (uint64, bool) {
	if data, err := os.ReadFile("/proc/self/statm"); err == nil {
		fields := strings.Fields(string(data))
		if len(fields) >= 2 {
			if pages, err := strconv.ParseUint(fields[1], 10, 64); err == nil {
				return pages * pageSize, true
			}
		}
	}
	data, err := os.ReadFile("/proc/self/status")
	if err != nil {
		return 0, false
	}
	for _, line := range strings.Split(string(data), "\n") {
		if strings.HasPrefix(line, "VmRSS:") {
			fields := strings.Fields(line)
			if len(fields) >= 2 {
				if kb, err := strconv.ParseUint(fields[1], 10, 64); err == nil {
					return kb * 1024, true
				}
			}
		}
	}
	return 0, false
}

// readDRMfdinfo reads per-process GPU engine busy time and VRAM counters from
// /proc/self/fdinfo (exposed by amdgpu/i915/xe drivers).
func readDRMfdinfo() (engines map[string]uint64, vramBytes uint64, hasEngines, hasVRAM bool) {
	entries, err := os.ReadDir("/proc/self/fdinfo")
	if err != nil {
		return nil, 0, false, false
	}
	engines = map[string]uint64{}
	for _, entry := range entries {
		if entry.IsDir() {
			continue
		}
		data, err := os.ReadFile("/proc/self/fdinfo/" + entry.Name())
		if err != nil {
			continue
		}
		for _, line := range strings.Split(string(data), "\n") {
			if strings.HasPrefix(line, "drm-engine-") {
				colon := strings.IndexByte(line, ':')
				if colon < 0 {
					continue
				}
				name := strings.TrimSpace(line[len("drm-engine-"):colon])
				if name == "" || strings.Contains(name, "capacity") {
					continue
				}
				fields := strings.Fields(strings.TrimSpace(line[colon+1:]))
				if len(fields) < 2 || fields[1] != "ns" {
					continue
				}
				val, err := strconv.ParseUint(fields[0], 10, 64)
				if err != nil {
					continue
				}
				if cur, ok := engines[name]; !ok || val > cur {
					engines[name] = val
				}
				hasEngines = true
			} else if strings.HasPrefix(line, "drm-memory-vram:") {
				colon := strings.IndexByte(line, ':')
				if colon < 0 {
					continue
				}
				fields := strings.Fields(strings.TrimSpace(line[colon+1:]))
				if len(fields) < 1 {
					continue
				}
				kb, err := strconv.ParseUint(fields[0], 10, 64)
				if err != nil {
					continue
				}
				if kb*1024 > vramBytes {
					vramBytes = kb * 1024
				}
				hasVRAM = true
			}
		}
	}
	return engines, vramBytes, hasEngines, hasVRAM
}
