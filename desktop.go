//go:build windows

// Tray icon, close-to-tray, global quick-add hotkey, mini mode and Windows notifications.
package main

import (
	_ "embed"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
	"unsafe"

	"golang.org/x/sys/windows"
	"golang.org/x/sys/windows/registry"
)

//go:embed icon-256.png
var iconPNG []byte

const appID = "FikerBiruk.CheckList"

var (
	shell32                 = windows.NewLazySystemDLL("shell32.dll")
	procShellNotifyIcon     = shell32.NewProc("Shell_NotifyIconW")
	procSetAppID            = shell32.NewProc("SetCurrentProcessExplicitAppUserModelID")
	procRegisterClassEx     = user32.NewProc("RegisterClassExW")
	procCreateWindowEx      = user32.NewProc("CreateWindowExW")
	procDefWindowProc       = user32.NewProc("DefWindowProcW")
	procCallWindowProc      = user32.NewProc("CallWindowProcW")
	procSetWindowLongPtr    = user32.NewProc("SetWindowLongPtrW")
	procLoadImage           = user32.NewProc("LoadImageW")
	procCreatePopupMenu     = user32.NewProc("CreatePopupMenu")
	procAppendMenu          = user32.NewProc("AppendMenuW")
	procTrackPopupMenu      = user32.NewProc("TrackPopupMenu")
	procDestroyMenu         = user32.NewProc("DestroyMenu")
	procGetCursorPos        = user32.NewProc("GetCursorPos")
	procPostMessage         = user32.NewProc("PostMessageW")
	procRegisterHotKey      = user32.NewProc("RegisterHotKey")
	procUnregisterHotKey    = user32.NewProc("UnregisterHotKey")
	procIsWindowVisible     = user32.NewProc("IsWindowVisible")
	procIsIconic            = user32.NewProc("IsIconic")
	procSetWindowPos        = user32.NewProc("SetWindowPos")
	procGetWindowRect       = user32.NewProc("GetWindowRect")
	procSystemParametersInf = user32.NewProc("SystemParametersInfoW")
	procGetDpiForWindow     = user32.NewProc("GetDpiForWindow")
	procRegisterWindowMsg   = user32.NewProc("RegisterWindowMessageW")
	procGetSystemMetrics    = user32.NewProc("GetSystemMetrics")
	kernel32                = windows.NewLazySystemDLL("kernel32.dll")
	procGetModuleHandle     = kernel32.NewProc("GetModuleHandleW")
)

const (
	wmClose         = 0x0010
	wmCommand       = 0x0111
	wmHotkey        = 0x0312
	wmTray          = 0x8001 // WM_APP+1
	wmNull          = 0x0000
	wmLButtonUp     = 0x0202
	wmRButtonUp     = 0x0205
	wmLButtonDbl    = 0x0203
	nimAdd          = 0
	nimDelete       = 2
	nimModify       = 1
	nifInfo         = 0x10
	niifUser        = 4
	niifLargeIcon   = 0x20
	ninBalloonClick = 0x405
	nifMessage      = 1
	nifIcon         = 2
	nifTip          = 4
)

type notifyIconData struct {
	CbSize           uint32
	HWnd             uintptr
	UID              uint32
	UFlags           uint32
	UCallbackMessage uint32
	HIcon            uintptr
	SzTip            [128]uint16
	DwState          uint32
	DwStateMask      uint32
	SzInfo           [256]uint16
	UVersion         uint32
	SzInfoTitle      [64]uint16
	DwInfoFlags      uint32
	GuidItem         windows.GUID
	HBalloonIcon     uintptr
}

type wndClassEx struct {
	CbSize        uint32
	Style         uint32
	LpfnWndProc   uintptr
	CbClsExtra    int32
	CbWndExtra    int32
	HInstance     uintptr
	HIcon         uintptr
	HCursor       uintptr
	HbrBackground uintptr
	LpszMenuName  *uint16
	LpszClassName *uint16
	HIconSm       uintptr
}

type rect struct{ Left, Top, Right, Bottom int32 }

var (
	mainHwnd      uintptr
	trayHwnd      uintptr
	oldMainProc   uintptr
	closeToTray   = true
	quitting      bool
	taskbarMsg    uintptr
	hotkeyOn      bool
	miniOn        bool
	miniKind      string
	savedRect     rect
	trayIcon      uintptr
	startHidden   bool
	pendingLaunch string
)

func u16(s string) *uint16 { p, _ := windows.UTF16PtrFromString(s); return p }

// setupDesktop runs on the UI thread after the main window exists.
func setupDesktop(hwnd uintptr) {
	mainHwnd = hwnd
	procSetAppID.Call(uintptr(unsafe.Pointer(u16(appID))))
	registerAppIdentity()
	oldMainProc, _, _ = procSetWindowLongPtr.Call(hwnd, ^uintptr(3) /* GWLP_WNDPROC = -4 */, windows.NewCallback(mainProc))
	hInst, _, _ := procGetModuleHandle.Call(0)
	cls := wndClassEx{LpfnWndProc: windows.NewCallback(trayProc), HInstance: hInst, LpszClassName: u16("CheckListTray")}
	cls.CbSize = uint32(unsafe.Sizeof(cls))
	procRegisterClassEx.Call(uintptr(unsafe.Pointer(&cls)))
	const wsExToolWindow = 0x80
	trayHwnd, _, _ = procCreateWindowEx.Call(wsExToolWindow, uintptr(unsafe.Pointer(u16("CheckListTray"))), uintptr(unsafe.Pointer(u16("CheckListTray"))), 0, 0, 0, 0, 0, 0, 0, hInst, 0)
	sm, _, _ := procGetSystemMetrics.Call(49) // SM_CXSMICON
	trayIcon, _, _ = procLoadImage.Call(hInst, 1, 1 /* IMAGE_ICON */, sm, sm, 0)
	taskbarMsg, _, _ = procRegisterWindowMsg.Call(uintptr(unsafe.Pointer(u16("TaskbarCreated"))))
	addTray()
	setHotkey("ctrl+shift+space")
	if startHidden {
		procShowWindow.Call(hwnd, 0) // SW_HIDE
	}
}

func addTray() {
	d := notifyIconData{HWnd: trayHwnd, UID: 1, UFlags: nifMessage | nifIcon | nifTip, UCallbackMessage: wmTray, HIcon: trayIcon}
	d.CbSize = uint32(unsafe.Sizeof(d))
	copy(d.SzTip[:], windows.StringToUTF16("CheckList"))
	procShellNotifyIcon.Call(nimAdd, uintptr(unsafe.Pointer(&d)))
}

func removeTray() {
	d := notifyIconData{HWnd: trayHwnd, UID: 1}
	d.CbSize = uint32(unsafe.Sizeof(d))
	procShellNotifyIcon.Call(nimDelete, uintptr(unsafe.Pointer(&d)))
}

func showMain() {
	if r, _, _ := procIsIconic.Call(mainHwnd); r != 0 {
		procShowWindow.Call(mainHwnd, 9) // SW_RESTORE
	} else {
		procShowWindow.Call(mainHwnd, 5) // SW_SHOW
	}
	procSetForegrnd.Call(mainHwnd)
}

func quitApp() {
	quitting = true
	removeTray()
	procUnregisterHotKey.Call(trayHwnd, 1)
	w.Terminate()
}

func evalJS(js string) { w.Dispatch(func() { w.Eval(js) }) }

func mainProc(hwnd, msg, wp, lp uintptr) uintptr {
	if msg == wmClose && closeToTray && !quitting {
		procShowWindow.Call(hwnd, 0)
		return 0
	}
	r, _, _ := procCallWindowProc.Call(oldMainProc, hwnd, msg, wp, lp)
	return r
}

func trayProc(hwnd, msg, wp, lp uintptr) uintptr {
	switch {
	case msg == wmTray && (lp&0xffff == wmLButtonUp || lp&0xffff == wmLButtonDbl || lp&0xffff == ninBalloonClick):
		showMain()
		return 0
	case msg == wmTray && lp&0xffff == wmRButtonUp:
		trayMenu()
		return 0
	case msg == wmHotkey:
		showMain()
		evalJS("window.openQuick && window.openQuick()")
		return 0
	case taskbarMsg != 0 && msg == taskbarMsg:
		addTray()
		return 0
	}
	r, _, _ := procDefWindowProc.Call(hwnd, msg, wp, lp)
	return r
}

func trayMenu() {
	m, _, _ := procCreatePopupMenu.Call()
	add := func(id uintptr, s string) { procAppendMenu.Call(m, 0, id, uintptr(unsafe.Pointer(u16(s)))) }
	add(1, "Open CheckList")
	add(2, "Quick add…")
	if miniOn {
		add(3, "Leave mini mode")
	} else {
		add(3, "Mini mode")
	}
	procAppendMenu.Call(m, 0x800 /* MF_SEPARATOR */, 0, 0)
	add(4, "Quit CheckList")
	var pt struct{ X, Y int32 }
	procGetCursorPos.Call(uintptr(unsafe.Pointer(&pt)))
	procSetForegrnd.Call(trayHwnd)
	cmd, _, _ := procTrackPopupMenu.Call(m, 0x100|0x2 /* TPM_RETURNCMD|TPM_RIGHTBUTTON */, uintptr(pt.X), uintptr(pt.Y), 0, trayHwnd, 0)
	procPostMessage.Call(trayHwnd, wmNull, 0, 0)
	procDestroyMenu.Call(m)
	switch cmd {
	case 1:
		showMain()
	case 2:
		showMain()
		evalJS("window.openQuick && window.openQuick()")
	case 3:
		setMini(!miniOn)
		showMain()
		evalJS("window.miniChanged && window.miniChanged(" + map[bool]string{true: "true", false: "false"}[miniOn] + ")")
	case 4:
		quitApp()
	}
}

// setHotkey registers the global quick-add shortcut ("" or "off" turns it off).
func setHotkey(combo string) bool {
	if hotkeyOn {
		procUnregisterHotKey.Call(trayHwnd, 1)
		hotkeyOn = false
	}
	mods, vk := uintptr(0x4000), uintptr(0) // MOD_NOREPEAT
	switch combo {
	case "ctrl+shift+space":
		mods |= 2 | 4
		vk = 0x20
	case "ctrl+alt+space":
		mods |= 2 | 1
		vk = 0x20
	case "ctrl+shift+a":
		mods |= 2 | 4
		vk = 'A'
	case "alt+shift+n":
		mods |= 1 | 4
		vk = 'N'
	default:
		return true
	}
	r, _, _ := procRegisterHotKey.Call(trayHwnd, 1, mods, vk)
	hotkeyOn = r != 0
	return hotkeyOn
}

func dpiScale() float64 {
	d, _, _ := procGetDpiForWindow.Call(mainHwnd)
	if d == 0 {
		return 1
	}
	return float64(d) / 96
}

// setMini turns the main window into a small always-on-top window in the
// top-right corner of the screen, or puts it back where it was.
func setMini(on bool) { setMiniSize(on, "") }

// setMiniSize does the same with a size: "note" is the taller pop-out notepad.
// Switching between the two while already on top just resizes.
func setMiniSize(on bool, kind string) {
	const swpShow, swpNoActivate = 0x40, 0x10
	hwndTop, hwndNoTop := ^uintptr(0), ^uintptr(1) // HWND_TOPMOST (-1), HWND_NOTOPMOST (-2)
	if on == miniOn && (!on || kind == miniKind) {
		return
	}
	if on {
		if !miniOn {
			procGetWindowRect.Call(mainHwnd, uintptr(unsafe.Pointer(&savedRect)))
		}
		var wa rect
		procSystemParametersInf.Call(0x30 /* SPI_GETWORKAREA */, 0, uintptr(unsafe.Pointer(&wa)), 0)
		s := dpiScale()
		wd, ht, m := int32(380*s), int32(540*s), int32(16*s)
		if kind == "note" {
			wd, ht = int32(440*s), int32(640*s)
		}
		miniKind = kind
		procSetWindowPos.Call(mainHwnd, hwndTop, uintptr(wa.Right-wd-m), uintptr(wa.Top+m), uintptr(wd), uintptr(ht), swpShow)
	} else {
		procSetWindowPos.Call(mainHwnd, hwndNoTop, uintptr(savedRect.Left), uintptr(savedRect.Top), uintptr(savedRect.Right-savedRect.Left), uintptr(savedRect.Bottom-savedRect.Top), swpShow)
	}
	miniOn = on
}

// registerAppIdentity gives notifications the CheckList name and icon, and
// lets checklist:// links (from clicked notifications) open the app.
func registerAppIdentity() {
	exe, _ := os.Executable()
	iconPath := filepath.Join(installDir, "icon.png")
	if _, err := os.Stat(iconPath); err != nil {
		os.MkdirAll(installDir, 0755)
		os.WriteFile(iconPath, iconPNG, 0644)
	}
	if k, _, err := registry.CreateKey(registry.CURRENT_USER, `Software\Classes\AppUserModelId\`+appID, registry.SET_VALUE); err == nil {
		k.SetStringValue("DisplayName", "CheckList")
		k.SetStringValue("IconUri", iconPath)
		k.Close()
	}
	if k, _, err := registry.CreateKey(registry.CURRENT_USER, `Software\Classes\checklist`, registry.SET_VALUE); err == nil {
		k.SetStringValue("", "URL:CheckList")
		k.SetStringValue("URL Protocol", "")
		k.Close()
	}
	if k, _, err := registry.CreateKey(registry.CURRENT_USER, `Software\Classes\checklist\shell\open\command`, registry.SET_VALUE); err == nil {
		k.SetStringValue("", `"`+exe+`" "%1"`)
		k.Close()
	}
}

func xmlEsc(s string) string {
	return strings.NewReplacer("&", "&amp;", "<", "&lt;", ">", "&gt;", `"`, "&quot;", "'", "&apos;").Replace(s)
}

// notify shows a Windows notification from CheckList's tray icon. Windows
// shows it as a normal notification; clicking it opens CheckList. If the tray
// icon isn't there, it falls back to a toast through PowerShell.
func notify(title, body string) error {
	if trayHwnd != 0 {
		d := notifyIconData{HWnd: trayHwnd, UID: 1, UFlags: nifInfo | nifIcon | nifTip, HIcon: trayIcon, DwInfoFlags: niifUser | niifLargeIcon, HBalloonIcon: bigIcon()}
		d.CbSize = uint32(unsafe.Sizeof(d))
		copy(d.SzTip[:], windows.StringToUTF16("CheckList"))
		copy(d.SzInfoTitle[:63], windows.StringToUTF16(clip(title, 63)))
		copy(d.SzInfo[:255], windows.StringToUTF16(clip(body, 255)))
		if r, _, _ := procShellNotifyIcon.Call(nimModify, uintptr(unsafe.Pointer(&d))); r != 0 {
			return nil
		}
		addTray()
		if r, _, _ := procShellNotifyIcon.Call(nimModify, uintptr(unsafe.Pointer(&d))); r != 0 {
			return nil
		}
	}
	return toastPS(title, body)
}

func clip(s string, n int) string {
	r := []rune(s)
	if len(r) > n-1 {
		return string(r[:n-2]) + "…"
	}
	return s
}

var bigIconH uintptr

func bigIcon() uintptr {
	if bigIconH == 0 {
		h, _, _ := procGetModuleHandle.Call(0)
		bigIconH, _, _ = procLoadImage.Call(h, 1, 1 /* IMAGE_ICON */, 64, 64, 0)
	}
	return bigIconH
}

func toastPS(title, body string) error {
	xml := `<toast activationType="protocol" launch="checklist://open"><visual><binding template="ToastGeneric"><text>` + xmlEsc(title) + `</text><text>` + xmlEsc(body) + `</text></binding></visual><audio src="ms-winsoundevent:Notification.Reminder"/></toast>`
	script := `[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$x = New-Object Windows.Data.Xml.Dom.XmlDocument
$x.LoadXml($env:CL_TOAST)
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('` + appID + `').Show([Windows.UI.Notifications.ToastNotification]::new($x))`
	cmd := exec.Command("powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script)
	cmd.Env = append(os.Environ(), "CL_TOAST="+xml)
	cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true, CreationFlags: 0x08000000}
	return cmd.Run()
}
