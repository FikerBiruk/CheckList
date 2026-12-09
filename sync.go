package main

// Sync between devices goes through a private GitHub repo that belongs to the
// user. This file keeps the GitHub key on this PC and relays the few GitHub
// calls the page needs. Calls are limited to that one repo.

import (
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strings"

	"golang.org/x/crypto/nacl/box"
)

var (
	syncPath = filepath.Join(dataDir, "sync.json")
	repoRe   = regexp.MustCompile(`^[A-Za-z0-9-]{1,39}/[A-Za-z0-9._-]{1,100}$`)
	ghPathRe = regexp.MustCompile(`^(contents/[A-Za-z0-9._/-]+|actions/workflows/[A-Za-z0-9._-]+/dispatches|actions/runs\?[A-Za-z0-9=&_-]*|actions/secrets/public-key|actions/secrets/CANVAS_TOKEN)$`)
)

type syncCfg struct {
	Repo  string `json:"repo"`
	Token string `json:"token"`
}

func loadSync() (*syncCfg, error) {
	b, err := os.ReadFile(syncPath)
	if err != nil {
		return nil, err
	}
	var c syncCfg
	if err := json.Unmarshal(b, &c); err != nil || c.Repo == "" || c.Token == "" {
		return nil, errors.New("sync isn't set up")
	}
	return &c, nil
}

func ghDo(c *syncCfg, method, url string, body io.Reader) (int, []byte, error) {
	req, _ := http.NewRequest(method, url, body)
	req.Header.Set("Authorization", "Bearer "+c.Token)
	req.Header.Set("Accept", "application/vnd.github+json")
	req.Header.Set("X-GitHub-Api-Version", "2022-11-28")
	req.Header.Set("User-Agent", "CheckList/"+Version)
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer resp.Body.Close()
	b, _ := io.ReadAll(io.LimitReader(resp.Body, 30<<20))
	return resp.StatusCode, b, nil
}

// syncSet checks that the key can write to a private repo, then saves it.
func syncSet(repo, token string) (any, error) {
	repo, token = strings.TrimSpace(repo), strings.TrimSpace(token)
	if !repoRe.MatchString(repo) {
		return map[string]any{"ok": false, "error": "The repo should look like yourname/CheckList-sync"}, nil
	}
	c := &syncCfg{repo, token}
	st, b, err := ghDo(c, "GET", "https://api.github.com/repos/"+repo, nil)
	if err != nil {
		return map[string]any{"ok": false, "error": "Couldn't reach GitHub. Check your internet."}, nil
	}
	if st == 401 {
		return map[string]any{"ok": false, "error": "GitHub didn't accept that key. Copy it again."}, nil
	}
	if st == 404 || st == 403 {
		return map[string]any{"ok": false, "error": "That key can't open " + repo + ". Make sure the key is for that repo."}, nil
	}
	var r struct {
		Private bool `json:"private"`
	}
	json.Unmarshal(b, &r)
	if !r.Private {
		return map[string]any{"ok": false, "error": repo + " is public. Make it private so nobody else can see your work."}, nil
	}
	os.MkdirAll(dataDir, 0700)
	j, _ := json.Marshal(c)
	return map[string]any{"ok": true}, os.WriteFile(syncPath, j, 0600)
}

func ghCall(method, path, body string) (any, error) {
	c, err := loadSync()
	if err != nil {
		return nil, err
	}
	if !ghPathRe.MatchString(path) || strings.Contains(path, "..") || (method != "GET" && method != "PUT" && method != "POST") {
		return nil, errors.New("not allowed")
	}
	var rd io.Reader
	if body != "" {
		rd = strings.NewReader(body)
	}
	st, b, err := ghDo(c, method, "https://api.github.com/repos/"+c.Repo+"/"+path, rd)
	if err != nil {
		return map[string]any{"status": 0}, nil
	}
	return map[string]any{"status": st, "body": string(b)}, nil
}

// ghSecretCanvas copies this PC's Canvas key into the repo as an encrypted
// GitHub secret, so the repo's scheduled job can read Canvas for the phone.
// The key never passes through the page.
func ghSecretCanvas() (any, error) {
	c, err := loadSync()
	if err != nil {
		return nil, err
	}
	a, err := os.ReadFile(authPath)
	if err != nil {
		return nil, errors.New("connect Canvas on this PC first")
	}
	tok := strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(string(a)), "Authorization: Bearer"))
	base := "https://api.github.com/repos/" + c.Repo + "/actions/secrets/"
	st, b, err := ghDo(c, "GET", base+"public-key", nil)
	if err != nil || st != 200 {
		return map[string]any{"ok": false, "status": st}, nil
	}
	var pk struct {
		KeyID string `json:"key_id"`
		Key   string `json:"key"`
	}
	json.Unmarshal(b, &pk)
	raw, err := base64.StdEncoding.DecodeString(pk.Key)
	if err != nil || len(raw) != 32 {
		return nil, errors.New("bad key from GitHub")
	}
	var k [32]byte
	copy(k[:], raw)
	sealed, err := box.SealAnonymous(nil, []byte(tok), &k, rand.Reader)
	if err != nil {
		return nil, err
	}
	j, _ := json.Marshal(map[string]string{"encrypted_value": base64.StdEncoding.EncodeToString(sealed), "key_id": pk.KeyID})
	st, _, err = ghDo(c, "PUT", base+"CANVAS_TOKEN", strings.NewReader(string(j)))
	if err != nil {
		return map[string]any{"ok": false, "status": 0}, nil
	}
	return map[string]any{"ok": st == 201 || st == 204, "status": st}, nil
}

func syncDispatch(method string, str func(int) string) (any, bool, error) {
	switch method {
	case "syncCfg":
		c, err := loadSync()
		if err != nil {
			return map[string]any{"on": false}, true, nil
		}
		return map[string]any{"on": true, "repo": c.Repo}, true, nil
	case "syncSet":
		r, err := syncSet(str(0), str(1))
		return r, true, err
	case "syncCode":
		c, err := loadSync()
		if err != nil {
			return nil, true, err
		}
		j, _ := json.Marshal(map[string]string{"r": c.Repo, "t": c.Token})
		return base64.RawURLEncoding.EncodeToString(j), true, nil
	case "syncOff":
		os.Remove(syncPath)
		return true, true, nil
	case "gh":
		r, err := ghCall(str(0), str(1), str(2))
		return r, true, err
	case "ghSecretCanvas":
		r, err := ghSecretCanvas()
		return r, true, err
	}
	return nil, false, nil
}
