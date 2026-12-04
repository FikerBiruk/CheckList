//go:build windows

package main

import "os"

func osOpen(p string) (*os.File, error)   { return os.Open(p) }
func osCreate(p string) (*os.File, error) { return os.Create(p) }
