//go:build !linux && !windows

package gioapp

type unsupportedDebugSampler struct{}

func newPlatformDebugSampler() debugPlatformSampler { return unsupportedDebugSampler{} }

func (unsupportedDebugSampler) sample() debugPlatformSample { return debugPlatformSample{} }
func (unsupportedDebugSampler) close()                      {}
