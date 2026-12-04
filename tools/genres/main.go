//go:build ignore

package main

import (
	"os"

	"github.com/tc-hib/winres"
	"github.com/tc-hib/winres/version"
)

func main() {
	f, err := os.Open(os.Args[1])
	if err != nil {
		panic(err)
	}
	ico, err := winres.LoadICO(f)
	if err != nil {
		panic(err)
	}
	rs := &winres.ResourceSet{}
	if err := rs.SetIcon(winres.ID(1), ico); err != nil {
		panic(err)
	}
	rs.SetManifest(winres.AppManifest{DPIAwareness: winres.DPIPerMonitorV2, UseCommonControlsV6: true, ExecutionLevel: winres.AsInvoker})
	v := version.Info{}
	v.SetFileVersion(os.Args[2])
	v.SetProductVersion(os.Args[2])
	v.Set(0, version.ProductName, "CheckList")
	v.Set(0, version.FileDescription, "CheckList")
	v.Set(0, version.OriginalFilename, "CheckList.exe")
	rs.SetVersionInfo(v)
	out, err := os.Create(os.Args[3])
	if err != nil {
		panic(err)
	}
	defer out.Close()
	if err := rs.WriteObject(out, winres.ArchAMD64); err != nil {
		panic(err)
	}
}
