//go:build windows

// Google Doc schedules: a second, normally hidden browser window shares
// CheckList's browser profile. The person signs in to Google there once; after
// that CheckList opens each schedule doc in the background and reads its tables.
package main

import (
	"fmt"
	"net/url"
	"regexp"
	"strings"
	"time"

	"github.com/jchv/go-webview2"
	"golang.org/x/sys/windows"
)

var (
	docWin     webview2.WebView
	docHwnd    uintptr
	docOldProc uintptr
	docQueue   []string
	docCur     string
	docVisible bool
	docTimer   *time.Timer
	docIDRe    = regexp.MustCompile(`^[\w-]{20,}$`)
	docPathRe  = regexp.MustCompile(`/document/(?:u/\d+/)?d/([\w-]{20,})`)
)

const docInit = `(function(){if(window.top!==window)return;var s=function(){try{window.cl_page(location.href,document.documentElement.outerHTML)}catch(e){}};if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',s);else s();})();`

// ensureDocWin creates the Google window on first use. UI thread only.
func ensureDocWin() bool {
	if docWin != nil {
		return true
	}
	docWin = webview2.NewWithOptions(webview2.WebViewOptions{
		AutoFocus: true,
		DataPath:  webDataDir,
		WindowOptions: webview2.WindowOptions{
			Title: "Sign in to Google - CheckList", Width: 520, Height: 720, IconId: 1, Center: true,
		},
	})
	if docWin == nil {
		return false
	}
	docHwnd = uintptr(docWin.Window())
	procShowWindow.Call(docHwnd, 0)
	// Closing this window must only hide it: destroying it would quit CheckList.
	docOldProc, _, _ = procSetWindowLongPtr.Call(docHwnd, ^uintptr(3), windows.NewCallback(docProc))
	docWin.Bind("cl_page", func(u, html string) { onDocPage(u, html) })
	docWin.Init(docInit)
	return true
}

func docProc(hwnd, msg, wp, lp uintptr) uintptr {
	if msg == wmClose {
		procShowWindow.Call(hwnd, 0)
		if docVisible {
			docVisible = false
			evalJS("window.__docClosed && window.__docClosed()")
		}
		docQueue, docCur = nil, ""
		return 0
	}
	r, _, _ := procCallWindowProc.Call(docOldProc, hwnd, msg, wp, lp)
	return r
}

func docURL(id string) string { return "https://docs.google.com/document/d/" + id + "/mobilebasic" }

func docNext() {
	if docTimer != nil {
		docTimer.Stop()
	}
	if len(docQueue) == 0 {
		docCur = ""
		return
	}
	docCur, docQueue = docQueue[0], docQueue[1:]
	id := docCur
	docWin.Navigate(docURL(id))
	docTimer = time.AfterFunc(60*time.Second, func() {
		w.Dispatch(func() {
			if docCur == id && !docVisible {
				evalJS(fmt.Sprintf("window.__docFailed && window.__docFailed(%s)", mustJSON(id)))
				docNext()
			}
		})
	})
}

// onDocPage runs for every page the Google window loads.
func onDocPage(u, html string) {
	pu, err := url.Parse(u)
	if err != nil {
		return
	}
	if pu.Host == "docs.google.com" && strings.HasSuffix(pu.Path, "/mobilebasic") {
		if m := docPathRe.FindStringSubmatch(pu.Path); m != nil {
			id := m[1]
			evalJS(fmt.Sprintf("window.__docLoaded && window.__docLoaded(%s, %s)", mustJSON(id), mustJSON(html)))
			if docVisible {
				docVisible = false
				procShowWindow.Call(docHwnd, 0)
			}
			if id == docCur {
				docNext()
			}
			return
		}
	}
	// A background fetch that lands anywhere else was sent to a sign-in page.
	if !docVisible && docCur != "" && pu.Host != "docs.google.com" {
		cur := docCur
		docQueue, docCur = nil, ""
		if docTimer != nil {
			docTimer.Stop()
		}
		evalJS(fmt.Sprintf("window.__docNeedsSignIn && window.__docNeedsSignIn(%s)", mustJSON(cur)))
	}
}

// docSignIn shows the Google window on the doc so the person can sign in once.
func docSignIn(id string) error {
	if !docIDRe.MatchString(id) {
		return fmt.Errorf("that doesn't look like a Google Doc link")
	}
	errc := make(chan error, 1)
	w.Dispatch(func() {
		if !ensureDocWin() {
			errc <- fmt.Errorf("couldn't open the Google window")
			return
		}
		docQueue, docCur, docVisible = nil, id, true
		docWin.Navigate(docURL(id))
		procShowWindow.Call(docHwnd, 5)
		procSetForegrnd.Call(docHwnd)
		errc <- nil
	})
	return <-errc
}

// docFetch loads each doc in the hidden window, one after another.
func docFetch(ids []string) {
	w.Dispatch(func() {
		if docVisible || docCur != "" || !ensureDocWin() {
			return
		}
		docQueue = nil
		for _, id := range ids {
			if docIDRe.MatchString(id) {
				docQueue = append(docQueue, id)
			}
		}
		docNext()
	})
}
