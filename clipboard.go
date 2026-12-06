//go:build windows

package main

import (
	"errors"
	"runtime"
	"strconv"
	"strings"
	"unsafe"

	"golang.org/x/sys/windows"
)

var (
	procOpenClipboard      = user32.NewProc("OpenClipboard")
	procCloseClipboard     = user32.NewProc("CloseClipboard")
	procGetClipboardData   = user32.NewProc("GetClipboardData")
	procRegisterClipFormat = user32.NewProc("RegisterClipboardFormatW")
	procGetClipboardSeqNum = user32.NewProc("GetClipboardSequenceNumber")
	procGlobalLock         = kernel32.NewProc("GlobalLock")
	procGlobalUnlock       = kernel32.NewProc("GlobalUnlock")
	procGlobalSize         = kernel32.NewProc("GlobalSize")
)

func clipSeq() uint32 { r, _, _ := procGetClipboardSeqNum.Call(); return uint32(r) }

// clipHTML returns the HTML on the clipboard (what Google Docs puts there on
// Ctrl+C), or "" if there is none. It is only called after the person clicks
// Update for a teacher schedule.
func clipHTML() (string, error) {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	f, _, _ := procRegisterClipFormat.Call(uintptr(unsafe.Pointer(u16("HTML Format"))))
	if r, _, _ := procOpenClipboard.Call(0); r == 0 {
		return "", errors.New("clipboard busy")
	}
	defer procCloseClipboard.Call()
	h, _, _ := procGetClipboardData.Call(f)
	if h == 0 {
		return "", nil
	}
	p, _, _ := procGlobalLock.Call(h)
	if p == 0 {
		return "", nil
	}
	defer procGlobalUnlock.Call(h)
	n, _, _ := procGlobalSize.Call(h)
	if n > 20<<20 {
		n = 20 << 20
	}
	raw := string(unsafe.Slice((*byte)(unsafe.Pointer(p)), n))
	raw = strings.TrimRight(raw, "\x00")
	off := func(key string) int {
		i := strings.Index(raw, key+":")
		if i < 0 {
			return -1
		}
		j := i + len(key) + 1
		k := j
		for k < len(raw) && raw[k] >= '0' && raw[k] <= '9' {
			k++
		}
		v, _ := strconv.Atoi(raw[j:k])
		return v
	}
	s, e := off("StartHTML"), off("EndHTML")
	if s >= 0 && e > s && e <= len(raw) {
		return raw[s:e], nil
	}
	if i := strings.Index(raw, "<"); i >= 0 {
		return raw[i:], nil
	}
	return "", nil
}

var (
	procEmptyClipboard   = user32.NewProc("EmptyClipboard")
	procSetClipboardData = user32.NewProc("SetClipboardData")
	procGlobalAlloc      = kernel32.NewProc("GlobalAlloc")
)

// setClipText puts plain text on the clipboard (for the "Copy setup script" button).
func setClipText(s string) error {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	u, err := windows.UTF16FromString(s)
	if err != nil {
		return err
	}
	if r, _, _ := procOpenClipboard.Call(0); r == 0 {
		return errors.New("clipboard busy, try again")
	}
	defer procCloseClipboard.Call()
	procEmptyClipboard.Call()
	h, _, _ := procGlobalAlloc.Call(0x0002 /* GMEM_MOVEABLE */, uintptr(len(u)*2))
	if h == 0 {
		return errors.New("out of memory")
	}
	p, _, _ := procGlobalLock.Call(h)
	copy(unsafe.Slice((*uint16)(unsafe.Pointer(p)), len(u)), u)
	procGlobalUnlock.Call(h)
	if r, _, _ := procSetClipboardData.Call(13 /* CF_UNICODETEXT */, h); r == 0 {
		return errors.New("couldn't set the clipboard")
	}
	return nil
}
