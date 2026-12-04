//go:build windows

package main

import (
	"crypto/sha256"
	"encoding/hex"
	"io"
)

func copyHash(dst io.Writer, src io.Reader) (string, error) {
	h := sha256.New()
	if _, err := io.Copy(io.MultiWriter(dst, h), src); err != nil {
		return "", err
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

func copyFile(src, dst string) error {
	in, err := osOpen(src)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := osCreate(dst)
	if err != nil {
		return err
	}
	if _, err := io.Copy(out, in); err != nil {
		out.Close()
		return err
	}
	return out.Close()
}
