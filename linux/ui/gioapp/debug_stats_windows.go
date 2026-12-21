//go:build windows

package gioapp

import (
	"math"
	"os"
	"strconv"
	"strings"
	"unsafe"

	"golang.org/x/sys/windows"
)

type windowsDebugSampler struct {
	pdh       *windowsPDH
	procK32   *windows.LazyProc
	procPsapi *windows.LazyProc
}

type windowsPDH struct {
	query        uintptr
	gpuCounter   uintptr
	vramCounter  uintptr
	pidPrefix    string
	procCollect  *windows.LazyProc
	procGetArray *windows.LazyProc
	procClose    *windows.LazyProc
}

type windowsProcessMemoryCounters struct {
	Cb                         uint32
	PageFaultCount             uint32
	PeakWorkingSetSize         uintptr
	WorkingSetSize             uintptr
	QuotaPeakPagedPoolUsage    uintptr
	QuotaPagedPoolUsage        uintptr
	QuotaPeakNonPagedPoolUsage uintptr
	QuotaNonPagedPoolUsage     uintptr
	PagefileUsage              uintptr
	PeakPagefileUsage          uintptr
}

const (
	pdhFmtDouble   = 0x00000200
	pdhFmtNoCap100 = 0x00008000
)

func newPlatformDebugSampler() debugPlatformSampler {
	s := &windowsDebugSampler{}
	kernel32 := windows.NewLazySystemDLL("kernel32.dll")
	psapi := windows.NewLazySystemDLL("psapi.dll")
	k32 := kernel32.NewProc("K32GetProcessMemoryInfo")
	if err := k32.Find(); err == nil {
		s.procK32 = k32
	}
	ps := psapi.NewProc("GetProcessMemoryInfo")
	if err := ps.Find(); err == nil {
		s.procPsapi = ps
	}
	s.pdh = newWindowsPDH()
	return s
}

func (s *windowsDebugSampler) sample() debugPlatformSample {
	var out debugPlatformSample
	if bytes, ok := s.processMemory(); ok {
		out.RAMBytes = bytes
		out.RAMOK = true
	}
	if s.pdh != nil {
		load, loadOK, used, vramOK := s.pdh.sample()
		if loadOK {
			out.GPULoad = load
			out.GPULoadOK = true
		}
		if vramOK {
			out.VRAMUsed = used
			out.VRAMOK = true
		}
	}
	return out
}

func (s *windowsDebugSampler) close() {
	if s.pdh != nil {
		s.pdh.close()
	}
}

func (s *windowsDebugSampler) processMemory() (uint64, bool) {
	var pmc windowsProcessMemoryCounters
	pmc.Cb = uint32(unsafe.Sizeof(pmc))
	handle := uintptr(windows.CurrentProcess())
	size := uintptr(unsafe.Sizeof(pmc))
	if s.procK32 != nil {
		if r, _, _ := s.procK32.Call(handle, uintptr(unsafe.Pointer(&pmc)), size); r != 0 {
			return uint64(pmc.WorkingSetSize), pmc.WorkingSetSize > 0
		}
	}
	if s.procPsapi != nil {
		pmc = windowsProcessMemoryCounters{Cb: uint32(unsafe.Sizeof(pmc))}
		if r, _, _ := s.procPsapi.Call(handle, uintptr(unsafe.Pointer(&pmc)), size); r != 0 {
			return uint64(pmc.WorkingSetSize), pmc.WorkingSetSize > 0
		}
	}
	return 0, false
}

func newWindowsPDH() *windowsPDH {
	dll := windows.NewLazySystemDLL("pdh.dll")
	procOpen := dll.NewProc("PdhOpenQueryW")
	procAdd := dll.NewProc("PdhAddEnglishCounterW")
	procCollect := dll.NewProc("PdhCollectQueryData")
	procGetArray := dll.NewProc("PdhGetFormattedCounterArrayW")
	procClose := dll.NewProc("PdhCloseQuery")
	for _, p := range []*windows.LazyProc{procOpen, procAdd, procCollect, procGetArray, procClose} {
		if err := p.Find(); err != nil {
			return nil
		}
	}
	var query uintptr
	if status, _, _ := procOpen.Call(0, 0, uintptr(unsafe.Pointer(&query))); uint32(status) != 0 || query == 0 {
		return nil
	}
	p := &windowsPDH{
		query: query, procCollect: procCollect, procGetArray: procGetArray, procClose: procClose,
		pidPrefix: "pid_" + strconv.Itoa(os.Getpid()) + "_",
	}
	add := func(path string) uintptr {
		u, err := windows.UTF16PtrFromString(path)
		if err != nil {
			return 0
		}
		var counter uintptr
		status, _, _ := procAdd.Call(query, uintptr(unsafe.Pointer(u)), 0, uintptr(unsafe.Pointer(&counter)))
		if uint32(status) != 0 {
			return 0
		}
		return counter
	}
	p.gpuCounter = add(`\GPU Engine(*)\Utilization Percentage`)
	p.vramCounter = add(`\GPU Process Memory(*)\Dedicated Usage`)
	if p.gpuCounter == 0 && p.vramCounter == 0 {
		p.close()
		return nil
	}
	// Prime the counters; PDH needs two collections to compute rates.
	_, _, _ = procCollect.Call(query)
	return p
}

func (p *windowsPDH) close() {
	if p != nil && p.query != 0 && p.procClose != nil {
		_, _, _ = p.procClose.Call(p.query)
		p.query = 0
	}
}

func (p *windowsPDH) counters(counter uintptr) ([]byte, uint32, bool) {
	if counter == 0 {
		return nil, 0, false
	}
	format := uintptr(pdhFmtDouble | pdhFmtNoCap100)
	var size, count uint32
	status, _, _ := p.procGetArray.Call(counter, format,
		uintptr(unsafe.Pointer(&size)), uintptr(unsafe.Pointer(&count)), 0)
	if size == 0 {
		return nil, 0, false
	}
	buf := make([]byte, size)
	status, _, _ = p.procGetArray.Call(counter, format,
		uintptr(unsafe.Pointer(&size)), uintptr(unsafe.Pointer(&count)), uintptr(unsafe.Pointer(&buf[0])))
	if uint32(status) != 0 || count == 0 {
		return nil, 0, false
	}
	return buf, count, true
}

// pdhItems decodes PDH_FMT_COUNTERVALUE_ITEM_W entries. On both 32-bit and
// 64-bit Windows the WCHAR pointer sits at offset 0 and the union double at
// offset 16, with a 24-byte item stride.
func pdhItemAt(buf []byte, index int) (name string, value float64, ok bool) {
	const itemSize = 24
	off := index * itemSize
	if off+itemSize > len(buf) {
		return "", 0, false
	}
	base := unsafe.Pointer(&buf[0])
	namePtr := *(*uintptr)(unsafe.Add(base, off))
	status := *(*uint32)(unsafe.Add(base, off+8))
	val := *(*float64)(unsafe.Add(base, off+16))
	if status != 0 && status != 1 {
		return "", 0, false
	}
	if math.IsNaN(val) || math.IsInf(val, 0) {
		return "", 0, false
	}
	if namePtr != 0 {
		name = windows.UTF16PtrToString((*uint16)(unsafe.Pointer(namePtr)))
	}
	return name, val, true
}

func (p *windowsPDH) sample() (load float64, loadOK bool, vramUsed uint64, vramOK bool) {
	if p == nil || p.query == 0 {
		return
	}
	if status, _, _ := p.procCollect.Call(p.query); uint32(status) != 0 {
		return
	}
	if buf, count, ok := p.counters(p.gpuCounter); ok {
		engines := map[string]float64{}
		for i := 0; i < int(count); i++ {
			name, val, ok := pdhItemAt(buf, i)
			if !ok || val < 0 || strings.Contains(name, "_Total") || !strings.HasPrefix(name, p.pidPrefix) {
				continue
			}
			key := "all"
			if idx := strings.LastIndex(name, "engtype_"); idx >= 0 {
				key = name[idx+len("engtype_"):]
			}
			engines[key] += val
		}
		for _, v := range engines {
			if !loadOK || v > load {
				load = v
				loadOK = true
			}
		}
		if loadOK {
			if load < 0 {
				load = 0
			} else if load > 100 {
				load = 100
			}
		}
	}
	if buf, count, ok := p.counters(p.vramCounter); ok {
		var total float64
		for i := 0; i < int(count); i++ {
			name, val, ok := pdhItemAt(buf, i)
			if !ok || val <= 0 || strings.Contains(name, "_Total") || !strings.HasPrefix(name, p.pidPrefix) {
				continue
			}
			total += val
		}
		if total > 0 {
			vramUsed = uint64(total)
			vramOK = true
		}
	}
	return
}
