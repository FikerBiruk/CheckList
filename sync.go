package main

// Sync between devices goes through the CheckList sync server. This file keeps
// this PC's sync account on disk and relays the page's calls to the server.
// Calls can only reach the server's sync API.

import (
	"encoding/base64"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
)

var (
	syncPath  = filepath.Join(dataDir, "sync.json")
	srvPathRe = regexp.MustCompile(`^(file/(state|pc-canvas|canvas|grades)|canvas-key|refresh|account|ask)$`)
	idRe      = regexp.MustCompile(`^[a-z0-9]{10,20}$`)
	keyRe     = regexp.MustCompile(`^[A-Za-z0-9_-]{20,80}$`)
)

type syncCfg struct {
	Server string `json:"server"`
	ID     string `json:"id"`
	Key    string `json:"key"`
}

func loadSync() (*syncCfg, error) {
	b, err := os.ReadFile(syncPath)
	if err != nil {
		return nil, err
	}
	var c syncCfg
	if err := json.Unmarshal(b, &c); err != nil || c.Server == "" || c.ID == "" || c.Key == "" {
		return nil, errors.New("sync isn't set up")
	}
	return &c, nil
}

func saveSync(c *syncCfg) error {
	os.MkdirAll(dataDir, 0700)
	j, _ := json.Marshal(c)
	return os.WriteFile(syncPath, j, 0600)
}

func okServer(s string) bool {
	u, err := url.Parse(s)
	return err == nil && u.Scheme == "https" && u.Path == "" && strings.HasSuffix(u.Host, ".workers.dev")
}

// serverURL reads the sync server's address from the CheckList repo, so the
// server can move without an app update.
func serverURL() (string, error) {
	req, _ := http.NewRequest("GET", "https://raw.githubusercontent.com/"+UpdateRepo+"/main/server.json", nil)
	req.Header.Set("Cache-Control", "no-cache")
	resp, err := httpc.Do(req)
	if err != nil {
		return "", errors.New("Couldn't reach the internet")
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		return "", errors.New("Sync isn't available yet")
	}
	var j struct {
		URL string `json:"url"`
	}
	json.NewDecoder(io.LimitReader(resp.Body, 4096)).Decode(&j)
	j.URL = strings.TrimRight(j.URL, "/")
	if !okServer(j.URL) {
		return "", errors.New("Sync isn't available yet")
	}
	return j.URL, nil
}

func srvDo(c *syncCfg, method, path, body string, auth bool) (int, string, error) {
	var rd io.Reader
	if body != "" {
		rd = strings.NewReader(body)
	}
	req, _ := http.NewRequest(method, c.Server+"/api/"+path, rd)
	if auth {
		req.Header.Set("Authorization", "Bearer "+c.ID+"."+c.Key)
	}
	req.Header.Set("User-Agent", "CheckList/"+Version)
	if body != "" {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := httpc.Do(req)
	if err != nil {
		return 0, "", err
	}
	defer resp.Body.Close()
	b, _ := io.ReadAll(io.LimitReader(resp.Body, 30<<20))
	return resp.StatusCode, string(b), nil
}

// syncNew makes a new sync account on the server for this person.
func syncNew() (any, error) {
	s, err := serverURL()
	if err != nil {
		return map[string]any{"ok": false, "error": err.Error()}, nil
	}
	c := &syncCfg{Server: s}
	st, b, err := srvDo(c, "POST", "account", "", false)
	if err != nil || st != 200 {
		msg := "Couldn't reach the sync server. Try again in a minute."
		var e struct{ Error string }
		if json.Unmarshal([]byte(b), &e) == nil && e.Error != "" {
			msg = e.Error
		}
		return map[string]any{"ok": false, "error": msg}, nil
	}
	var a struct{ ID, Key string }
	json.Unmarshal([]byte(b), &a)
	if !idRe.MatchString(a.ID) || !keyRe.MatchString(a.Key) {
		return map[string]any{"ok": false, "error": "The sync server sent something odd. Try again."}, nil
	}
	c.ID, c.Key = a.ID, a.Key
	return map[string]any{"ok": true}, saveSync(c)
}

// syncJoin connects this PC to an existing sync account from a setup code.
func syncJoin(id, key string) (any, error) {
	if !idRe.MatchString(id) || !keyRe.MatchString(key) {
		return map[string]any{"ok": false, "error": "That doesn't look like a setup code."}, nil
	}
	s, err := serverURL()
	if err != nil {
		return map[string]any{"ok": false, "error": err.Error()}, nil
	}
	c := &syncCfg{s, id, key}
	st, _, err := srvDo(c, "GET", "canvas-key", "", true)
	if err != nil {
		return map[string]any{"ok": false, "error": "Couldn't reach the sync server."}, nil
	}
	if st != 200 {
		return map[string]any{"ok": false, "error": "That setup code doesn't work. Copy a fresh one from your other device."}, nil
	}
	return map[string]any{"ok": true}, saveSync(c)
}

// srvCanvasKey gives the server this PC's Canvas key, so it can read Canvas
// for the phone. The key goes straight from this file to the server.
func srvCanvasKey(base string) (any, error) {
	c, err := loadSync()
	if err != nil {
		return nil, err
	}
	a, err := os.ReadFile(authPath)
	if err != nil {
		return nil, errors.New("connect Canvas on this PC first")
	}
	tok := strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(string(a)), "Authorization: Bearer"))
	j, _ := json.Marshal(map[string]string{"base": base, "token": tok})
	st, _, err := srvDo(c, "PUT", "canvas-key", string(j), true)
	if err != nil {
		return map[string]any{"ok": false, "status": 0}, nil
	}
	return map[string]any{"ok": st == 204, "status": st}, nil
}

func syncDispatch(method string, str func(int) string) (any, bool, error) {
	switch method {
	case "syncCfg":
		c, err := loadSync()
		if err != nil {
			return map[string]any{"on": false}, true, nil
		}
		return map[string]any{"on": true, "server": c.Server}, true, nil
	case "syncNew":
		r, err := syncNew()
		return r, true, err
	case "syncSet":
		r, err := syncJoin(str(0), str(1))
		return r, true, err
	case "syncCode":
		c, err := loadSync()
		if err != nil {
			return nil, true, err
		}
		j, _ := json.Marshal(map[string]string{"i": c.ID, "k": c.Key})
		return base64.RawURLEncoding.EncodeToString(j), true, nil
	case "syncOff":
		os.Remove(syncPath)
		return true, true, nil
	case "srv":
		c, err := loadSync()
		if err != nil {
			return nil, true, err
		}
		m, p := str(0), str(1)
		if !srvPathRe.MatchString(p) || (m != "GET" && m != "PUT" && m != "POST" && m != "DELETE") {
			return nil, true, errors.New("not allowed")
		}
		st, b, err := srvDo(c, m, p, str(2), true)
		if err != nil {
			return map[string]any{"status": 0}, true, nil
		}
		return map[string]any{"status": st, "body": b}, true, nil
	case "srvCanvasKey":
		r, err := srvCanvasKey(str(0))
		return r, true, err
	}
	return nil, false, nil
}
