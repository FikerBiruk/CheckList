//go:build windows

package edge

import (
	"math"
	"unsafe"
)

// SetZoom sets the page zoom, like Ctrl+plus in a browser (1.0 = 100%).
// The double goes in a register; Go's Windows syscalls also load it into XMM1.
func (i *ICoreWebView2Controller) SetZoom(f float64) bool {
	r, _, _ := i.vtbl.PutZoomFactor.Call(uintptr(unsafe.Pointer(i)), uintptr(math.Float64bits(f)))
	return r == 0
}
