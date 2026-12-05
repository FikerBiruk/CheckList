package webview2

import "github.com/jchv/go-webview2/pkg/edge"

// SetTransparentBackground makes the page background see-through so the
// window's Mica backdrop shows behind transparent parts of the page.
func (w *webview) SetTransparentBackground() bool {
	c, ok := w.browser.(*edge.Chromium)
	if !ok {
		return false
	}
	ctl := c.GetController()
	if ctl == nil {
		return false
	}
	c2 := ctl.GetICoreWebView2Controller2()
	if c2 == nil {
		return false
	}
	return c2.PutDefaultBackgroundColor(edge.COREWEBVIEW2_COLOR{A: 0}) == nil
}

// SetZoom scales the whole page (1.0 = 100%).
func (w *webview) SetZoom(f float64) bool {
	c, ok := w.browser.(*edge.Chromium)
	if !ok {
		return false
	}
	ctl := c.GetController()
	if ctl == nil {
		return false
	}
	return ctl.SetZoom(f)
}
