//go:build windows

// CheckList: a Canvas to-do list in its own window.
// Data lives in %USERPROFILE%\.canvas-todo (shared with earlier versions).
// The app installs itself to %LOCALAPPDATA%\Programs\CheckList and updates itself from GitHub.
package main

import (
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"time"
	"unsafe"

	"github.com/jchv/go-webview2"
	"golang.org/x/sys/windows"
	"golang.org/x/sys/windows/registry"
)

// Set at build time with -ldflags "-X main.Version=... -X main.UpdateRepo=owner/repo".
var (
	Version    = "1.0.0"
	UpdateRepo = ""
)

//go:embed ui/index.html
var uiHTML string

var (
	home, _    = os.UserHomeDir()
	dataDir    = filepath.Join(home, ".canvas-todo")
	statePath  = filepath.Join(dataDir, "state.json")
	authPath   = filepath.Join(dataDir, "auth.txt")
	installDir = filepath.Join(os.Getenv("LOCALAPPDATA"), "Programs", "CheckList")
	installExe = filepath.Join(installDir, "CheckList.exe")
	webDataDir = filepath.Join(os.Getenv("LOCALAPPDATA"), "CheckList", "WebView2")
	httpc      = &http.Client{Timeout: 45 * time.Second}
	stateMu    sync.Mutex
	w          webview2.WebView
)

const uninstallKey = `Software\Microsoft\Windows\CurrentVersion\Uninstall\CheckList`
const runKey = `Software\Microsoft\Windows\CurrentVersion\Run`

func main() {
	os.MkdirAll(dataDir, 0700)
	if len(os.Args) > 1 && os.Args[1] == "--uninstall" {
		uninstall()
		return
	}
	for _, a := range os.Args[1:] {
		if a == "--background" {
			startHidden = true
		}
		if strings.HasPrefix(strings.ToLower(a), "checklist:") {
			pendingLaunch = a
		}
	}
	self, _ := os.Executable()
	if !strings.EqualFold(filepath.Clean(self), filepath.Clean(installExe)) {
		if err := install(self); err != nil {
			msgBox("CheckList couldn't install itself:\n\n"+err.Error()+"\n\nIt will run from where it is instead.", 0x30)
		} else {
			exec.Command(installExe).Start()
			return
		}
	}
	os.Remove(filepath.Join(installDir, "CheckList.old.exe"))

	// One window at a time: if CheckList is already open, bring it forward.
	name, _ := windows.UTF16PtrFromString("Local\\CheckListSingleInstance")
	h, err := windows.CreateMutex(nil, false, name)
	if err == windows.ERROR_ALREADY_EXISTS {
		focusExisting()
		return
	}
	defer windows.CloseHandle(h)

	w = webview2.NewWithOptions(webview2.WebViewOptions{
		Debug:     false,
		AutoFocus: true,
		DataPath:  webDataDir,
		WindowOptions: webview2.WindowOptions{
			Title: "CheckList", Width: 1000, Height: 740, IconId: 1, Center: true,
		},
	})
	if w == nil {
		msgBox("CheckList needs Microsoft Edge WebView2, which comes with Windows 11 and recent Windows 10.\n\nInstall it from https://go.microsoft.com/fwlink/p/?LinkId=2124703 and try again.", 0x10)
		return
	}
	defer w.Destroy()
	w.SetSize(380, 480, webview2.HintMin)
	hwnd := uintptr(w.Window())
	applyTheme(hwnd, nil)
	setupDesktop(hwnd)
	w.Bind("cl_call", func(id int, method string, args string) {
		go func() {
			res, err := dispatch(method, json.RawMessage(args))
			var js string
			if err != nil {
				js = fmt.Sprintf("window.__clDone(%d,false,%s)", id, mustJSON(err.Error()))
			} else {
				js = fmt.Sprintf("window.__clDone(%d,true,%s)", id, mustJSON(res))
			}
			w.Dispatch(func() { w.Eval(js) })
		}()
	})
	w.SetHtml(uiHTML)
	w.Run()
}

func mustJSON(v any) string { b, _ := json.Marshal(v); return string(b) }

// ---------- calls from the page ----------

func dispatch(method string, raw json.RawMessage) (any, error) {
	var a []json.RawMessage
	json.Unmarshal(raw, &a)
	str := func(i int) string {
		var s string
		if i < len(a) {
			json.Unmarshal(a[i], &s)
		}
		return s
	}
	switch method {
	case "zoom":
		var f float64
		fmt.Sscan(str(0), &f)
		if f < 0.7 || f > 1.6 {
			return nil, errors.New("zoom out of range")
		}
		ok := make(chan bool, 1)
		w.Dispatch(func() {
			z, is := w.(interface{ SetZoom(float64) bool })
			ok <- is && z.SetZoom(f)
		})
		return <-ok, nil
	case "notify":
		return true, notify(str(0), str(1))
	case "setCloseToTray":
		closeToTray = str(0) != "off"
		return true, nil
	case "setHotkey":
		ok := make(chan bool, 1)
		w.Dispatch(func() { ok <- setHotkey(str(0)) })
		return <-ok, nil
	case "setMini":
		done := make(chan bool, 1)
		w.Dispatch(func() { setMini(str(0) == "on"); done <- miniOn })
		return <-done, nil
	case "quit":
		w.Dispatch(quitApp)
		return true, nil
	case "canvasWrite":
		return canvasWrite(str(0), str(1), str(2), str(3))
	case "setClip":
		return true, setClipText(str(0))
	case "clipSeq":
		return clipSeq(), nil
	case "clipHTML":
		return clipHTML()
	case "fetchSchedule":
		u := str(0)
		if !strings.HasPrefix(u, "https://script.google.com/macros/s/") {
			return nil, errors.New("that isn't an Apps Script web app link")
		}
		resp, err := httpc.Get(u)
		if err != nil {
			return map[string]any{"status": 0, "error": err.Error()}, nil
		}
		defer resp.Body.Close()
		b, _ := io.ReadAll(io.LimitReader(resp.Body, 8<<20))
		return map[string]any{"status": resp.StatusCode, "type": resp.Header.Get("Content-Type"), "body": string(b)}, nil
	case "theme":
		return currentTheme, nil
	case "setDark":
		dark := str(0) == "on"
		w.Dispatch(func() { setDarkTitleBar(uintptr(w.Window()), dark) })
		return true, nil
	case "version":
		return map[string]any{"version": Version, "updates": UpdateRepo != ""}, nil
	case "loadState":
		stateMu.Lock()
		defer stateMu.Unlock()
		b, err := os.ReadFile(statePath)
		if err != nil {
			return "{}", nil
		}
		return string(b), nil
	case "saveState":
		stateMu.Lock()
		defer stateMu.Unlock()
		tmp := statePath + ".tmp"
		if err := os.WriteFile(tmp, []byte(str(0)), 0600); err != nil {
			return nil, err
		}
		return true, os.Rename(tmp, statePath)
	case "hasToken":
		_, err := os.Stat(authPath)
		return err == nil, nil
	case "setToken":
		tok := strings.TrimSpace(strings.NewReplacer("\r", "", "\n", "", `"`, "").Replace(str(0)))
		return true, os.WriteFile(authPath, []byte("Authorization: Bearer "+tok), 0600)
	case "canvas":
		return canvasGet(str(0), str(1))
	case "openUrl":
		u := str(0)
		if !strings.HasPrefix(u, "https://") {
			return nil, errors.New("only https links")
		}
		return true, shellOpen(u)
	case "getAutostart":
		k, err := registry.OpenKey(registry.CURRENT_USER, runKey, registry.QUERY_VALUE)
		if err != nil {
			return false, nil
		}
		defer k.Close()
		_, _, err = k.GetStringValue("CheckList")
		return err == nil, nil
	case "setAutostart":
		k, _, err := registry.CreateKey(registry.CURRENT_USER, runKey, registry.SET_VALUE)
		if err != nil {
			return nil, err
		}
		defer k.Close()
		if str(0) == "on" {
			return true, k.SetStringValue("CheckList", `"`+installExe+`" --background`)
		}
		k.DeleteValue("CheckList")
		return true, nil
	case "checkUpdate":
		return checkUpdate()
	case "applyUpdate":
		return applyUpdate()
	case "restart":
		exe, _ := os.Executable()
		cmd := exec.Command("cmd", "/c", "timeout", "/t", "1", "/nobreak", ">nul", "&", "start", "", exe)
		cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true, CreationFlags: 0x08000000}
		cmd.Start()
		w.Dispatch(func() { w.Terminate() })
		return true, nil
	}
	return nil, errors.New("unknown call " + method)
}

func canvasGet(base, url string) (any, error) {
	base = strings.TrimRight(base, "/")
	if !strings.HasPrefix(base, "https://") || !strings.HasPrefix(url, base+"/api/v1/") {
		return nil, errors.New("bad Canvas address")
	}
	b, err := os.ReadFile(authPath)
	if err != nil {
		return map[string]any{"status": 401}, nil
	}
	tok := strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(string(b)), "Authorization: Bearer"))
	req, _ := http.NewRequest("GET", url, nil)
	req.Header.Set("Authorization", "Bearer "+tok)
	req.Header.Set("User-Agent", "CheckList/"+Version)
	resp, err := httpc.Do(req)
	if err != nil {
		return map[string]any{"status": 0, "error": err.Error()}, nil
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 20<<20))
	return map[string]any{"status": resp.StatusCode, "link": resp.Header.Get("Link"), "body": string(body)}, nil
}

// canvasWrite marks items done or not done in Canvas's own planner. Only the
// planner-overrides endpoint is allowed.
func canvasWrite(method, base, url, body string) (any, error) {
	base = strings.TrimRight(base, "/")
	if (method != "POST" && method != "PUT") || !strings.HasPrefix(base, "https://") || !strings.HasPrefix(url, base+"/api/v1/planner/overrides") {
		return nil, errors.New("not allowed")
	}
	b, err := os.ReadFile(authPath)
	if err != nil {
		return map[string]any{"status": 401}, nil
	}
	tok := strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(string(b)), "Authorization: Bearer"))
	req, _ := http.NewRequest(method, url, strings.NewReader(body))
	req.Header.Set("Authorization", "Bearer "+tok)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("User-Agent", "CheckList/"+Version)
	resp, err := httpc.Do(req)
	if err != nil {
		return map[string]any{"status": 0, "error": err.Error()}, nil
	}
	defer resp.Body.Close()
	rb, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	return map[string]any{"status": resp.StatusCode, "body": string(rb)}, nil
}

// ---------- updates (from github.com/<UpdateRepo>, file latest.json on main) ----------

type release struct {
	Version string `json:"version"`
	URL     string `json:"url"`
	SHA256  string `json:"sha256"`
	Notes   string `json:"notes"`
}

func fetchRelease() (*release, error) {
	if UpdateRepo == "" {
		return nil, errors.New("updates aren't set up")
	}
	resp, err := httpc.Get("https://raw.githubusercontent.com/" + UpdateRepo + "/main/latest.json?t=" + fmt.Sprint(time.Now().Unix()))
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		return nil, fmt.Errorf("update server said %d", resp.StatusCode)
	}
	var r release
	if err := json.NewDecoder(resp.Body).Decode(&r); err != nil {
		return nil, err
	}
	return &r, nil
}

func newer(a, b string) bool { // is a newer than b?
	pa, pb := strings.Split(a, "."), strings.Split(b, ".")
	for i := 0; i < 3; i++ {
		var x, y int
		if i < len(pa) {
			fmt.Sscan(pa[i], &x)
		}
		if i < len(pb) {
			fmt.Sscan(pb[i], &y)
		}
		if x != y {
			return x > y
		}
	}
	return false
}

func checkUpdate() (any, error) {
	r, err := fetchRelease()
	if err != nil {
		return nil, err
	}
	return map[string]any{"available": newer(r.Version, Version), "version": r.Version, "notes": r.Notes}, nil
}

func applyUpdate() (any, error) {
	r, err := fetchRelease()
	if err != nil {
		return nil, err
	}
	if !newer(r.Version, Version) {
		return false, nil
	}
	if !strings.HasPrefix(r.URL, "https://github.com/"+UpdateRepo+"/") && !strings.HasPrefix(r.URL, "https://raw.githubusercontent.com/"+UpdateRepo+"/") {
		return nil, errors.New("update link isn't from the CheckList repo")
	}
	resp, err := httpc.Get(r.URL)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		return nil, fmt.Errorf("download failed (%d)", resp.StatusCode)
	}
	exe, _ := os.Executable()
	dir := filepath.Dir(exe)
	newPath := filepath.Join(dir, "CheckList.new.exe")
	f, err := os.Create(newPath)
	if err != nil {
		return nil, err
	}
	sum, err := copyHash(f, resp.Body)
	f.Close()
	if err != nil {
		os.Remove(newPath)
		return nil, err
	}
	if !strings.EqualFold(sum, r.SHA256) {
		os.Remove(newPath)
		return nil, errors.New("downloaded update failed its safety check")
	}
	oldPath := filepath.Join(dir, "CheckList.old.exe")
	os.Remove(oldPath)
	if err := os.Rename(exe, oldPath); err != nil {
		return nil, err
	}
	if err := os.Rename(newPath, exe); err != nil {
		os.Rename(oldPath, exe)
		return nil, err
	}
	return true, nil
}

// ---------- install / uninstall ----------

func install(self string) error {
	if err := os.MkdirAll(installDir, 0755); err != nil {
		return err
	}
	if err := copyFile(self, installExe); err != nil {
		return fmt.Errorf("copying the app: %w (if CheckList is open, close it and try again)", err)
	}
	ps(`$s=New-Object -ComObject WScript.Shell
foreach($p in @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))){
 $l=$s.CreateShortcut((Join-Path $p 'CheckList.lnk')); $l.TargetPath='` + installExe + `'; $l.WorkingDirectory='` + installDir + `'; $l.Save() }
$old=Join-Path ([Environment]::GetFolderPath('Startup')) 'CheckList helper.lnk'; if(Test-Path $old){ Remove-Item $old }`)
	k, _, err := registry.CreateKey(registry.CURRENT_USER, uninstallKey, registry.SET_VALUE)
	if err == nil {
		k.SetStringValue("DisplayName", "CheckList")
		k.SetStringValue("DisplayVersion", Version)
		k.SetStringValue("Publisher", "CheckList")
		k.SetStringValue("DisplayIcon", installExe)
		k.SetStringValue("InstallLocation", installDir)
		k.SetStringValue("UninstallString", `"`+installExe+`" --uninstall`)
		k.SetDWordValue("NoModify", 1)
		k.SetDWordValue("NoRepair", 1)
		k.Close()
	}
	return nil
}

func uninstall() {
	if msgBox("Uninstall CheckList?\n\nYour Canvas token and checked-off items stay saved in your .canvas-todo folder, so reinstalling picks up where you left off.", 0x24) != 6 {
		return
	}
	ps(`$s=@([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))
foreach($p in $s){ $f=Join-Path $p 'CheckList.lnk'; if(Test-Path $f){ Remove-Item $f } }`)
	registry.DeleteKey(registry.CURRENT_USER, uninstallKey)
	registry.DeleteKey(registry.CURRENT_USER, `Software\Classes\checklist\shell\open\command`)
	registry.DeleteKey(registry.CURRENT_USER, `Software\Classes\checklist\shell\open`)
	registry.DeleteKey(registry.CURRENT_USER, `Software\Classes\checklist\shell`)
	registry.DeleteKey(registry.CURRENT_USER, `Software\Classes\checklist`)
	registry.DeleteKey(registry.CURRENT_USER, `Software\Classes\AppUserModelId\`+appID)
	if k, err := registry.OpenKey(registry.CURRENT_USER, runKey, registry.SET_VALUE); err == nil {
		k.DeleteValue("CheckList")
		k.Close()
	}
	cmd := exec.Command("cmd", "/c", "timeout", "/t", "2", "/nobreak", ">nul", "&", "rmdir", "/s", "/q", installDir)
	cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true, CreationFlags: 0x08000000}
	cmd.Start()
}

// ---------- small helpers ----------

func ps(script string) {
	cmd := exec.Command("powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script)
	cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true, CreationFlags: 0x08000000}
	cmd.Run()
}

func shellOpen(u string) error {
	verb, _ := windows.UTF16PtrFromString("open")
	file, _ := windows.UTF16PtrFromString(u)
	return windows.ShellExecute(0, verb, file, nil, nil, windows.SW_SHOWNORMAL)
}

var (
	user32          = windows.NewLazySystemDLL("user32.dll")
	procMessageBox  = user32.NewProc("MessageBoxW")
	procFindWindow  = user32.NewProc("FindWindowW")
	procShowWindow  = user32.NewProc("ShowWindow")
	procSetForegrnd = user32.NewProc("SetForegroundWindow")
)

func msgBox(text string, flags uintptr) int {
	t, _ := windows.UTF16PtrFromString(text)
	c, _ := windows.UTF16PtrFromString("CheckList")
	r, _, _ := procMessageBox.Call(0, uintptr(unsafe.Pointer(t)), uintptr(unsafe.Pointer(c)), flags)
	return int(r)
}

func focusExisting() {
	t, _ := windows.UTF16PtrFromString("CheckList")
	h, _, _ := procFindWindow.Call(0, uintptr(unsafe.Pointer(t)))
	if h != 0 {
		procShowWindow.Call(h, 9) // SW_RESTORE
		procSetForegrnd.Call(h)
	}
}
