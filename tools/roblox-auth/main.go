package main

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

const (
	redirectURI = "http://localhost:47231/oauth/callback"
	authURL     = "https://apis.roblox.com/oauth/v1/authorize"
	tokenURL    = "https://apis.roblox.com/oauth/v1/token"
	userInfoURL = "https://apis.roblox.com/oauth/v1/userinfo"
)

type status struct {
	State       string    `json:"state"`
	Message     string    `json:"message,omitempty"`
	UserID      string    `json:"userId,omitempty"`
	Username    string    `json:"username,omitempty"`
	DisplayName string    `json:"displayName,omitempty"`
	ProfileURL  string    `json:"profileUrl,omitempty"`
	UpdatedAt   time.Time `json:"updatedAt"`
}

type tokenResponse struct {
	AccessToken  string `json:"access_token"`
	RefreshToken string `json:"refresh_token"`
	TokenType    string `json:"token_type"`
	ExpiresIn    int    `json:"expires_in"`
}

type storedSession struct {
	ClientID     string `json:"clientId"`
	ClientSecret string `json:"clientSecret"`
	AccessToken  string `json:"accessToken"`
	RefreshToken string `json:"refreshToken"`
	ExpiresAt    int64  `json:"expiresAt"`
}

type loginCredentials struct {
	ClientID     string `json:"clientId"`
	ClientSecret string `json:"clientSecret"`
}

type userInfo struct {
	Subject           string `json:"sub"`
	Name              string `json:"name"`
	PreferredUsername string `json:"preferred_username"`
	Profile           string `json:"profile"`
}

func main() {
	loginMode := flag.Bool("login", false, "start Roblox OAuth sign-in using credentials from stdin")
	logout := flag.Bool("logout", false, "disconnect the Roblox account")
	printToken := flag.Bool("token", false, "print a current access token for the asset converter")
	flag.Parse()

	dir, err := appDataDir()
	if err != nil {
		return
	}
	statusPath := filepath.Join(dir, "roblox-auth-status.json")
	accountPath := filepath.Join(dir, "roblox-account.json")

	if *printToken {
		token, err := currentAccessToken()
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		fmt.Print(token)
		return
	}
	if *logout {
		_ = os.Remove(sessionPath())
		_ = os.Remove(accountPath)
		writeStatus(statusPath, status{State: "signed_out", Message: "Roblox account disconnected"})
		return
	}
	if !*loginMode {
		writeStatus(statusPath, status{State: "error", Message: "Start sign-in from RBX2EXE Settings → Roblox."})
		return
	}
	var credentials loginCredentials
	if err := json.NewDecoder(io.LimitReader(os.Stdin, 64<<10)).Decode(&credentials); err != nil {
		writeStatus(statusPath, status{State: "error", Message: "Could not read Roblox OAuth app credentials."})
		return
	}
	credentials.ClientID = strings.TrimSpace(credentials.ClientID)
	credentials.ClientSecret = strings.TrimSpace(credentials.ClientSecret)
	if credentials.ClientID == "" || credentials.ClientSecret == "" {
		writeStatus(statusPath, status{State: "error", Message: "Both Roblox OAuth Client ID and Client Secret are required."})
		return
	}

	writeStatus(statusPath, status{State: "pending", Message: "Waiting for Roblox authorization in your browser."})
	if err := login(credentials.ClientID, credentials.ClientSecret, statusPath, accountPath); err != nil {
		writeStatus(statusPath, status{State: "error", Message: err.Error()})
	}
}

func appDataDir() (string, error) {
	root := os.Getenv("LOCALAPPDATA")
	if root == "" {
		return "", errors.New("LOCALAPPDATA is not available")
	}
	dir := filepath.Join(root, "CondeCodeStudio")
	if err := os.MkdirAll(dir, 0700); err != nil {
		return "", err
	}
	return dir, nil
}

func sessionPath() string {
	root := os.Getenv("LOCALAPPDATA")
	return filepath.Join(root, "CondeCodeStudio", "roblox-session.bin")
}

func randomURLToken(size int) (string, error) {
	data := make([]byte, size)
	if _, err := rand.Read(data); err != nil {
		return "", err
	}
	return base64.RawURLEncoding.EncodeToString(data), nil
}

func writeStatus(path string, value status) {
	value.UpdatedAt = time.Now().UTC()
	data, err := json.MarshalIndent(value, "", "  ")
	if err != nil {
		return
	}
	tmp := path + ".tmp"
	if os.WriteFile(tmp, data, 0600) == nil {
		_ = os.Rename(tmp, path)
	}
}

func login(clientID, clientSecret, statusPath, accountPath string) error {
	listener, err := net.Listen("tcp", "localhost:47231")
	if err != nil {
		return fmt.Errorf("cannot open the local Roblox sign-in callback (localhost:47231): %w", err)
	}
	defer listener.Close()

	state, err := randomURLToken(32)
	if err != nil {
		return fmt.Errorf("create OAuth state: %w", err)
	}
	verifier, err := randomURLToken(48)
	if err != nil {
		return fmt.Errorf("create PKCE verifier: %w", err)
	}
	challengeHash := sha256.Sum256([]byte(verifier))
	challenge := base64.RawURLEncoding.EncodeToString(challengeHash[:])

	query := url.Values{}
	query.Set("client_id", clientID)
	query.Set("redirect_uri", redirectURI)
	query.Set("scope", "openid profile legacy-asset:manage")
	query.Set("response_type", "code")
	query.Set("state", state)
	query.Set("code_challenge", challenge)
	query.Set("code_challenge_method", "S256")
	query.Set("prompt", "login")

	type callbackResult struct {
		code string
		err  error
	}
	result := make(chan callbackResult, 1)
	mux := http.NewServeMux()
	mux.HandleFunc("/oauth/callback", func(w http.ResponseWriter, r *http.Request) {
		q := r.URL.Query()
		if q.Get("state") != state {
			http.Error(w, "Invalid sign-in state. Return to RBX2EXE and try again.", http.StatusBadRequest)
			select {
			case result <- callbackResult{err: errors.New("Roblox sign-in state did not match; please try again.")}:
			default:
			}
			return
		}
		if oauthErr := q.Get("error"); oauthErr != "" {
			description := q.Get("error_description")
			if description == "" {
				description = oauthErr
			}
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			_, _ = io.WriteString(w, "<html><body><h2>Roblox sign-in was not completed.</h2>You can close this tab and return to RBX2EXE.</body></html>")
			select {
			case result <- callbackResult{err: fmt.Errorf("Roblox authorization was declined: %s", description)}:
			default:
			}
			return
		}
		code := q.Get("code")
		if code == "" {
			http.Error(w, "Roblox did not return an authorization code.", http.StatusBadRequest)
			select {
			case result <- callbackResult{err: errors.New("Roblox did not return an authorization code.")}:
			default:
			}
			return
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = io.WriteString(w, "<!doctype html><html><body style='font:16px Segoe UI;background:#17191f;color:#eee;padding:40px'><h2>Roblox account connected</h2>You can close this tab and return to RBX2EXE.</body></html>")
		select {
		case result <- callbackResult{code: code}:
		default:
		}
	})

	server := &http.Server{Handler: mux, ReadHeaderTimeout: 5 * time.Second}
	go func() { _ = server.Serve(listener) }()
	defer func() {
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		defer cancel()
		_ = server.Shutdown(ctx)
	}()

	target := authURL + "?" + query.Encode()
	if err := exec.Command("rundll32.exe", "url.dll,FileProtocolHandler", target).Start(); err != nil {
		return fmt.Errorf("cannot open the default browser: %w", err)
	}

	var callback callbackResult
	select {
	case callback = <-result:
	case <-time.After(4 * time.Minute):
		return errors.New("Roblox sign-in timed out. Click Login with Roblox and try again.")
	}
	if callback.err != nil {
		return callback.err
	}

	form := url.Values{}
	form.Set("grant_type", "authorization_code")
	form.Set("client_id", clientID)
	// This is the PKCE public-client exchange: send the verifier below and
	// deliberately omit client_secret from the authorization-code request.
	form.Set("code", callback.code)
	form.Set("redirect_uri", redirectURI)
	form.Set("code_verifier", verifier)

	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, tokenURL, strings.NewReader(form.Encode()))
	if err != nil {
		return err
	}
	request.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	response, err := http.DefaultClient.Do(request)
	if err != nil {
		return fmt.Errorf("Roblox token exchange failed: %w", err)
	}
	defer response.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(response.Body, 1<<20))
	if response.StatusCode < 200 || response.StatusCode >= 300 {
		return fmt.Errorf("Roblox token exchange returned HTTP %d: %s", response.StatusCode, strings.TrimSpace(string(body)))
	}
	var token tokenResponse
	if err := json.Unmarshal(body, &token); err != nil || token.AccessToken == "" {
		return errors.New("Roblox returned an invalid sign-in token response.")
	}
	if token.RefreshToken == "" {
		return errors.New("Roblox did not return a refresh token. Check the OAuth app and its Client Secret.")
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, userInfoURL, nil)
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+token.AccessToken)
	userResponse, err := http.DefaultClient.Do(req)
	if err != nil {
		return fmt.Errorf("cannot read Roblox account profile: %w", err)
	}
	defer userResponse.Body.Close()
	userBody, _ := io.ReadAll(io.LimitReader(userResponse.Body, 1<<20))
	if userResponse.StatusCode < 200 || userResponse.StatusCode >= 300 {
		return fmt.Errorf("Roblox profile request returned HTTP %d: %s", userResponse.StatusCode, strings.TrimSpace(string(userBody)))
	}
	var user userInfo
	if err := json.Unmarshal(userBody, &user); err != nil || user.Subject == "" {
		return errors.New("Roblox returned an invalid account profile.")
	}
	if user.PreferredUsername == "" {
		user.PreferredUsername = user.Name
	}
	if user.Name == "" {
		user.Name = user.PreferredUsername
	}

	session := storedSession{
		ClientID: clientID, ClientSecret: clientSecret,
		AccessToken: token.AccessToken, RefreshToken: token.RefreshToken,
		ExpiresAt: time.Now().Add(time.Duration(token.ExpiresIn) * time.Second).Unix(),
	}
	if err := saveSession(session); err != nil {
		return fmt.Errorf("could not securely save the Roblox session: %w", err)
	}

	linked := status{
		State: "connected", UserID: user.Subject,
		Username: user.PreferredUsername, DisplayName: user.Name,
		ProfileURL: user.Profile,
		Message: "Roblox account connected; Asset Delivery access is enabled.",
	}
	data, err := json.MarshalIndent(linked, "", "  ")
	if err != nil {
		return err
	}
	tmp := accountPath + ".tmp"
	if err := os.WriteFile(tmp, data, 0600); err != nil {
		return fmt.Errorf("save Roblox account: %w", err)
	}
	if err := os.Rename(tmp, accountPath); err != nil {
		_ = os.Remove(tmp)
		return fmt.Errorf("finish saving Roblox account: %w", err)
	}
	writeStatus(statusPath, linked)
	return nil
}

func currentAccessToken() (string, error) {
	session, err := loadSession()
	if err != nil {
		return "", errors.New("no Roblox account is connected; sign in from Settings → Roblox first")
	}
	if session.AccessToken != "" && time.Now().Unix() < session.ExpiresAt-60 {
		return session.AccessToken, nil
	}
	if session.RefreshToken == "" || session.ClientID == "" || session.ClientSecret == "" {
		return "", errors.New("Roblox session expired; sign in again from Settings → Roblox")
	}

	form := url.Values{}
	form.Set("grant_type", "refresh_token")
	form.Set("client_id", session.ClientID)
	form.Set("client_secret", session.ClientSecret)
	form.Set("refresh_token", session.RefreshToken)
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, tokenURL, strings.NewReader(form.Encode()))
	if err != nil {
		return "", err
	}
	request.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	response, err := http.DefaultClient.Do(request)
	if err != nil {
		return "", fmt.Errorf("Roblox token refresh failed: %w", err)
	}
	defer response.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(response.Body, 1<<20))
	if response.StatusCode < 200 || response.StatusCode >= 300 {
		return "", fmt.Errorf("Roblox token refresh returned HTTP %d: %s", response.StatusCode, strings.TrimSpace(string(body)))
	}
	var refreshed tokenResponse
	if err := json.Unmarshal(body, &refreshed); err != nil || refreshed.AccessToken == "" {
		return "", errors.New("Roblox returned an invalid refreshed token.")
	}
	session.AccessToken = refreshed.AccessToken
	if refreshed.RefreshToken != "" {
		session.RefreshToken = refreshed.RefreshToken
	}
	session.ExpiresAt = time.Now().Add(time.Duration(refreshed.ExpiresIn) * time.Second).Unix()
	if err := saveSession(session); err != nil {
		return "", fmt.Errorf("could not securely update the Roblox session: %w", err)
	}
	return session.AccessToken, nil
}
