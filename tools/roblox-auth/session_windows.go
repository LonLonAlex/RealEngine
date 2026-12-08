//go:build windows

package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"syscall"
	"unsafe"
)

type dpapiBlob struct {
	cbData uint32
	pbData *byte
}

var (
	crypt32Proc         = syscall.NewLazyDLL("crypt32.dll")
	cryptProtectProc    = crypt32Proc.NewProc("CryptProtectData")
	cryptUnprotectProc  = crypt32Proc.NewProc("CryptUnprotectData")
	kernel32Proc        = syscall.NewLazyDLL("kernel32.dll")
	localFreeProc       = kernel32Proc.NewProc("LocalFree")
)

const cryptProtectUIForbidden = 0x1

func dpapiProtect(input []byte) ([]byte, error) {
	if len(input) == 0 {
		return nil, fmt.Errorf("cannot protect an empty Roblox session")
	}
	in := dpapiBlob{cbData: uint32(len(input)), pbData: &input[0]}
	var out dpapiBlob
	ok, _, callErr := cryptProtectProc.Call(
		uintptr(unsafe.Pointer(&in)), 0, 0, 0, 0,
		cryptProtectUIForbidden, uintptr(unsafe.Pointer(&out)),
	)
	if ok == 0 {
		return nil, fmt.Errorf("Windows DPAPI encryption failed: %w", callErr)
	}
	defer localFreeProc.Call(uintptr(unsafe.Pointer(out.pbData)))
	return append([]byte(nil), unsafe.Slice(out.pbData, out.cbData)...), nil
}

func dpapiUnprotect(input []byte) ([]byte, error) {
	if len(input) == 0 {
		return nil, fmt.Errorf("encrypted Roblox session is empty")
	}
	in := dpapiBlob{cbData: uint32(len(input)), pbData: &input[0]}
	var out dpapiBlob
	var description *uint16
	ok, _, callErr := cryptUnprotectProc.Call(
		uintptr(unsafe.Pointer(&in)), uintptr(unsafe.Pointer(&description)),
		0, 0, 0, cryptProtectUIForbidden, uintptr(unsafe.Pointer(&out)),
	)
	if ok == 0 {
		return nil, fmt.Errorf("Windows DPAPI could not decrypt the Roblox session: %w", callErr)
	}
	defer localFreeProc.Call(uintptr(unsafe.Pointer(out.pbData)))
	if description != nil {
		defer localFreeProc.Call(uintptr(unsafe.Pointer(description)))
	}
	return append([]byte(nil), unsafe.Slice(out.pbData, out.cbData)...), nil
}

func saveSession(session storedSession) error {
	if _, err := appDataDir(); err != nil {
		return err
	}
	plain, err := json.Marshal(session)
	if err != nil {
		return err
	}
	encrypted, err := dpapiProtect(plain)
	if err != nil {
		return err
	}
	path := sessionPath()
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, encrypted, 0600); err != nil {
		return err
	}
	if err := os.Rename(tmp, path); err != nil {
		_ = os.Remove(tmp)
		return err
	}
	return nil
}

func loadSession() (storedSession, error) {
	var session storedSession
	encrypted, err := os.ReadFile(sessionPath())
	if err != nil {
		return session, err
	}
	plain, err := dpapiUnprotect(encrypted)
	if err != nil {
		return session, err
	}
	if err := json.Unmarshal(plain, &session); err != nil {
		return session, err
	}
	if session.ClientID == "" || session.RefreshToken == "" {
		return session, fmt.Errorf("Roblox session is incomplete")
	}
	return session, nil
}

func secureSessionPath() string {
	return filepath.Clean(sessionPath())
}
