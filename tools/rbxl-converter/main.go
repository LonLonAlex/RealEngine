package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"

	"github.com/robloxapi/rbxfile"
	"github.com/robloxapi/rbxfile/rbxl"
	"github.com/robloxapi/rbxfile/rbxlx"
)

const (
	maxAssetBytes = 128 << 20
	maxAssetCount = 300
)

var assetIDPattern = regexp.MustCompile(`(?i)(?:rbxassetid://|[?&]id=)([0-9]{1,20})`)

var imageAssetProperties = map[string]bool{
	"texture": true, "textureid": true, "image": true,
	"graphic": true, "shirttemplate": true, "pantstemplate": true,
	"face": true, "colormapcontent": true, "normalmapcontent": true,
	"roughnessmapcontent": true, "metalnessmapcontent": true,
	"skyboxbk": true, "skyboxdn": true, "skyboxft": true,
	"skyboxlf": true, "skyboxrt": true, "skyboxup": true,
}

type assetLocationResponse struct {
	Location string `json:"location"`
}

func main() {
	if err := run(os.Args); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func run(args []string) error {
	if len(args) < 3 || len(args) > 4 {
		return fmt.Errorf("usage: RBX2RBXLX.exe <input.rbxl|input.rbxlx> <output.rbxlx> [assets-folder]")
	}

	inputPath, outputPath := args[1], args[2]
	inputExt := strings.ToLower(filepath.Ext(inputPath))
	if inputExt != ".rbxl" && inputExt != ".rbxlx" {
		return fmt.Errorf("unsupported input extension %q; expected .rbxl or .rbxlx", filepath.Ext(inputPath))
	}
	if !strings.EqualFold(filepath.Ext(outputPath), ".rbxlx") {
		return fmt.Errorf("output must use the .rbxlx extension")
	}

	assetsDir := filepath.Join(filepath.Dir(outputPath), "Assets")
	if len(args) == 4 && strings.TrimSpace(args[3]) != "" {
		assetsDir = args[3]
	}

	input, err := os.Open(inputPath)
	if err != nil {
		return fmt.Errorf("open input: %w", err)
	}
	defer input.Close()

	var root *rbxfile.Root
	var warnings error
	if inputExt == ".rbxl" {
		root, warnings, err = (rbxl.Decoder{Mode: rbxl.Place}).Decode(input)
	} else {
		root, warnings, err = (rbxlx.Decoder{}).Decode(input)
	}
	if warnings != nil {
		fmt.Fprintf(os.Stderr, "Roblox place decoder warning: %v\n", warnings)
	}
	if err != nil {
		return fmt.Errorf("decode Roblox place: %w", err)
	}

	if err := os.MkdirAll(assetsDir, 0o755); err != nil {
		return fmt.Errorf("create assets folder: %w", err)
	}

	// Copy user-supplied local assets beside the source place before adding
	// any assets retrieved through the authenticated Open Cloud API.
	sourceAssets := filepath.Join(filepath.Dir(inputPath), "Assets")
	if err := copyDirectory(sourceAssets, assetsDir); err != nil {
		return fmt.Errorf("copy local Assets folder: %w", err)
	}

	apiKey := strings.TrimSpace(os.Getenv("RBX2EXE_ROBLOX_API_KEY"))
	if apiKey == "" {
		fmt.Fprintln(os.Stderr,
			"RBX2EXE_ROBLOX_API_KEY is not set: local Assets were copied; cloud asset IDs remain unchanged.")
	} else {
		downloaded, failed := collectAndDownloadAssets(root, assetsDir, apiKey)
		fmt.Fprintf(os.Stderr,
			"Asset cache: %d downloaded, %d unavailable or not authorized.\n",
			downloaded, failed)
	}

	if err := os.MkdirAll(filepath.Dir(outputPath), 0o755); err != nil {
		return fmt.Errorf("create output folder: %w", err)
	}
	output, err := os.Create(outputPath)
	if err != nil {
		return fmt.Errorf("create output: %w", err)
	}
	keepOutput := false
	defer func() {
		_ = output.Close()
		if !keepOutput {
			_ = os.Remove(outputPath)
		}
	}()

	warnings, err = (rbxlx.Encoder{}).Encode(output, root)
	if warnings != nil {
		fmt.Fprintf(os.Stderr, "RBXLX encoder warning: %v\n", warnings)
	}
	if err != nil {
		return fmt.Errorf("encode RBXLX: %w", err)
	}
	if err := output.Sync(); err != nil {
		return fmt.Errorf("flush output: %w", err)
	}
	keepOutput = true
	fmt.Printf("Imported %s -> %s (%d root instance(s))\n",
		inputPath, outputPath, len(root.Instances))
	return nil
}

func copyDirectory(source, destination string) error {
	info, err := os.Stat(source)
	if os.IsNotExist(err) {
		return nil
	}
	if err != nil {
		return err
	}
	if !info.IsDir() {
		return fmt.Errorf("%s is not a directory", source)
	}

	sourceAbs, err := filepath.Abs(source)
	if err != nil {
		return err
	}
	destinationAbs, err := filepath.Abs(destination)
	if err != nil {
		return err
	}
	if strings.EqualFold(sourceAbs, destinationAbs) {
		return nil
	}

	return filepath.WalkDir(source, func(path string, entry os.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		relative, err := filepath.Rel(source, path)
		if err != nil {
			return err
		}
		target := filepath.Join(destination, relative)

		if entry.Type()&os.ModeSymlink != 0 {
			return nil
		}
		if entry.IsDir() {
			return os.MkdirAll(target, 0o755)
		}
		if !entry.Type().IsRegular() {
			return nil
		}

		if err := os.MkdirAll(filepath.Dir(target), 0o755); err != nil {
			return err
		}
		in, err := os.Open(path)
		if err != nil {
			return err
		}
		defer in.Close()

		out, err := os.OpenFile(target, os.O_CREATE|os.O_TRUNC|os.O_WRONLY, 0o644)
		if err != nil {
			return err
		}
		_, copyErr := io.Copy(out, in)
		closeErr := out.Close()
		if copyErr != nil {
			return copyErr
		}
		return closeErr
	})
}

func collectAndDownloadAssets(root *rbxfile.Root, assetsDir, apiKey string) (downloaded, failed int) {
	client := &http.Client{Timeout: 45 * time.Second}
	cache := make(map[string]string)
	seen := make(map[string]bool)

	var walk func(*rbxfile.Instance)
	walk = func(instance *rbxfile.Instance) {
		if instance == nil {
			return
		}

		for propertyName, originalValue := range instance.Properties {
			if !imageAssetProperties[strings.ToLower(propertyName)] {
				continue
			}
			value := assetValueString(originalValue)
			assetID := extractAssetID(value)
			if assetID == "" || seen[assetID] {
				continue
			}
			seen[assetID] = true
			if len(seen) > maxAssetCount {
				fmt.Fprintf(os.Stderr, "Asset limit (%d) reached; remaining cloud IDs are left unchanged.\n", maxAssetCount)
				return
			}

			relativePath, ok := cache[assetID]
			if !ok {
				var err error
				relativePath, err = downloadAsset(client, apiKey, assetID, assetsDir)
				if err != nil {
					failed++
					fmt.Fprintf(os.Stderr, "Asset %s not cached: %v\n", assetID, err)
					continue
				}
				cache[assetID] = relativePath
				downloaded++
				// Avoid burst requests against the asset delivery service.
				time.Sleep(150 * time.Millisecond)
			}

			instance.Properties[propertyName] = replaceAssetValueType(originalValue, relativePath)
		}

		for _, child := range instance.Children {
			walk(child)
		}
	}

	for _, instance := range root.Instances {
		walk(instance)
	}
	return downloaded, failed
}

func assetValueString(value rbxfile.Value) string {
	switch v := value.(type) {
	case rbxfile.ValueContent:
		return string(v)
	case rbxfile.ValueString:
		return string(v)
	case rbxfile.ValueProtectedString:
		return string(v)
	default:
		return ""
	}
}

func replaceAssetValueType(original rbxfile.Value, value string) rbxfile.Value {
	switch original.(type) {
	case rbxfile.ValueContent:
		return rbxfile.ValueContent([]byte(value))
	case rbxfile.ValueProtectedString:
		return rbxfile.ValueProtectedString([]byte(value))
	default:
		return rbxfile.ValueString([]byte(value))
	}
}

func extractAssetID(value string) string {
	match := assetIDPattern.FindStringSubmatch(strings.TrimSpace(value))
	if len(match) != 2 {
		return ""
	}
	if _, err := strconv.ParseUint(match[1], 10, 64); err != nil {
		return ""
	}
	return match[1]
}

func downloadAsset(client *http.Client, apiKey, assetID, assetsDir string) (string, error) {
	assetFolder := filepath.Join(assetsDir, "RobloxAssets")
	if err := os.MkdirAll(assetFolder, 0o755); err != nil {
		return "", err
	}

	endpoint := "https://apis.roblox.com/asset-delivery-api/v1/assetId/" + assetID
	ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
	defer cancel()

	request, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
	if err != nil {
		return "", err
	}
	request.Header.Set("x-api-key", apiKey)
	request.Header.Set("Accept", "application/json")

	response, err := client.Do(request)
	if err != nil {
		return "", err
	}
	defer response.Body.Close()
	if response.StatusCode < 200 || response.StatusCode >= 300 {
		body, _ := io.ReadAll(io.LimitReader(response.Body, 2048))
		return "", fmt.Errorf("asset lookup returned HTTP %d: %s", response.StatusCode, strings.TrimSpace(string(body)))
	}

	var location assetLocationResponse
	if err := json.NewDecoder(io.LimitReader(response.Body, 1<<20)).Decode(&location); err != nil {
		return "", fmt.Errorf("decode asset location: %w", err)
	}
	if !strings.HasPrefix(location.Location, "https://") {
		return "", fmt.Errorf("asset delivery response did not contain a valid HTTPS location")
	}

	// Do not forward the API key to the temporary CDN URL.
	contentRequest, err := http.NewRequestWithContext(ctx, http.MethodGet, location.Location, nil)
	if err != nil {
		return "", err
	}
	contentResponse, err := client.Do(contentRequest)
	if err != nil {
		return "", err
	}
	defer contentResponse.Body.Close()
	if contentResponse.StatusCode < 200 || contentResponse.StatusCode >= 300 {
		return "", fmt.Errorf("asset CDN returned HTTP %d", contentResponse.StatusCode)
	}

	data, err := io.ReadAll(io.LimitReader(contentResponse.Body, maxAssetBytes+1))
	if err != nil {
		return "", err
	}
	if len(data) == 0 || len(data) > maxAssetBytes {
		return "", fmt.Errorf("asset content is empty or exceeds %d bytes", maxAssetBytes)
	}

	extension := detectAssetExtension(data)
	fileName := assetID + extension
	targetPath := filepath.Join(assetFolder, fileName)
	if err := os.WriteFile(targetPath, data, 0o644); err != nil {
		return "", err
	}

	return filepath.ToSlash(filepath.Join("Assets", "RobloxAssets", fileName)), nil
}

func detectAssetExtension(data []byte) string {
	switch {
	case bytes.HasPrefix(data, []byte{0x89, 'P', 'N', 'G', 0x0D, 0x0A, 0x1A, 0x0A}):
		return ".png"
	case bytes.HasPrefix(data, []byte{0xFF, 0xD8, 0xFF}):
		return ".jpg"
	case bytes.HasPrefix(data, []byte("GIF87a")) || bytes.HasPrefix(data, []byte("GIF89a")):
		return ".gif"
	case len(data) >= 12 && string(data[:4]) == "RIFF" && string(data[8:12]) == "WEBP":
		return ".webp"
	case len(data) >= 4 && string(data[:4]) == "glTF":
		return ".glb"
	default:
		return ".asset"
	}
}
