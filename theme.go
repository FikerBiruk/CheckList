//go:build windows

package main

import (
	"fmt"
	"unsafe"

	"golang.org/x/sys/windows"
	"golang.org/x/sys/windows/registry"
)

var (
	dwmapi                    = windows.NewLazySystemDLL("dwmapi.dll")
	procDwmSetWindowAttribute = dwmapi.NewProc("DwmSetWindowAttribute")
	procDwmExtendFrame        = dwmapi.NewProc("DwmExtendFrameIntoClientArea")
)

const (
	dwmwaUseImmersiveDarkMode = 20
	dwmwaSystemBackdropType   = 38
	dwmsbtMainWindow          = 2 // Mica
)

type themeInfo struct {
	Mica   bool   `json:"mica"`
	Dark   bool   `json:"dark"`
	Accent string `json:"accent"`
	Build  uint32 `json:"build"`
}

var currentTheme themeInfo

func setDWMInt(hwnd uintptr, attr uint32, v int32) bool {
	r, _, _ := procDwmSetWindowAttribute.Call(hwnd, uintptr(attr), uintptr(unsafe.Pointer(&v)), 4)
	return r == 0
}

// systemDark reports whether Windows apps are set to dark mode.
func systemDark() bool {
	k, err := registry.OpenKey(registry.CURRENT_USER, `Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`, registry.QUERY_VALUE)
	if err != nil {
		return false
	}
	defer k.Close()
	v, _, err := k.GetIntegerValue("AppsUseLightTheme")
	return err == nil && v == 0
}

// systemAccent returns the Windows accent color as #rrggbb, or "" if unknown.
func systemAccent() string {
	k, err := registry.OpenKey(registry.CURRENT_USER, `Software\Microsoft\Windows\DWM`, registry.QUERY_VALUE)
	if err != nil {
		return ""
	}
	defer k.Close()
	v, _, err := k.GetIntegerValue("AccentColor") // stored as 0xAABBGGRR
	if err != nil {
		return ""
	}
	return fmt.Sprintf("#%02x%02x%02x", v&0xff, (v>>8)&0xff, (v>>16)&0xff)
}

// applyTheme gives the window a dark or light title bar and, on Windows 11
// 22H2 or newer, the Mica backdrop. It reports whether Mica is on.
func applyTheme(hwnd uintptr, transparent func() bool) themeInfo {
	t := themeInfo{Dark: systemDark(), Accent: systemAccent(), Build: windows.RtlGetVersion().BuildNumber}
	if t.Dark {
		setDWMInt(hwnd, dwmwaUseImmersiveDarkMode, 1)
	}
	if t.Build >= 22621 {
		margins := [4]int32{-1, -1, -1, -1}
		r, _, _ := procDwmExtendFrame.Call(hwnd, uintptr(unsafe.Pointer(&margins)))
		if r == 0 && setDWMInt(hwnd, dwmwaSystemBackdropType, dwmsbtMainWindow) {
			t.Mica = transparent()
		}
	}
	currentTheme = t
	return t
}

func setDarkTitleBar(hwnd uintptr, dark bool) {
	v := int32(0)
	if dark {
		v = 1
	}
	setDWMInt(hwnd, dwmwaUseImmersiveDarkMode, v)
	currentTheme.Dark = dark
}
