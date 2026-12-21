//go:build linux

package gioapp

import (
	"strings"
	"testing"
	"time"
)

func TestLinuxDebugSamplerReadsProcessMemory(t *testing.T) {
	s := newPlatformDebugSampler()
	defer s.close()
	sample := s.sample()
	if !sample.RAMOK || sample.RAMBytes == 0 {
		t.Fatalf("process RSS unavailable: %+v", sample)
	}
}

func TestNvidiaPMonParsesOwnProcess(t *testing.T) {
	s := &linuxDebugSampler{}
	sample := "# gpu pid type sm mem enc dec jpg ofa command\n" +
		"    0 111 G 12 5 - - - - other\n" +
		"    0 222 G 37 18 - - - - aura\n"
	s.readNvidiaPMon(strings.NewReader(sample), "222")
	if load, ok := s.pmonSample(time.Now()); !ok || load != 37 {
		t.Fatalf("pmon sample = %v, %v; want 37, true", load, ok)
	}
}
