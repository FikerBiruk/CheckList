module checklist

go 1.24

replace golang.org/x/sys => github.com/golang/sys v0.30.0

require (
	github.com/jchv/go-webview2 v0.0.0-20260205173254-56598839c808
	golang.org/x/crypto v0.33.0
	golang.org/x/sys v0.30.0
)

require (
	github.com/jchv/go-winloader v0.0.0-20250406163304-c1995be93bd1 // indirect
	github.com/nfnt/resize v0.0.0-20180221191011-83c6a9932646 // indirect
	github.com/tc-hib/winres v0.3.1 // indirect
	golang.org/x/image v0.12.0 // indirect
)

replace golang.org/x/image => github.com/golang/image v0.24.0

replace github.com/jchv/go-webview2 => ./third_party/go-webview2

replace golang.org/x/crypto => github.com/golang/crypto v0.33.0
