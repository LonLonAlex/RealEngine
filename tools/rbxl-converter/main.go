package main

import (
	"bytes"
	"context"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"

	"github.com/klauspost/compress/zstd"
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

	// Recent Roblox Studio builds may store RBXL chunks as Zstandard frames.
	// The pinned rbxfile decoder understands LZ4, so normalize only ZSTD
	// chunks to raw chunks before handing the stream to that decoder.
	var decoderInput io.Reader = input
	var normalizedFile *os.File
	if inputExt == ".rbxl" {
		normalizedFile, err = os.CreateTemp("", "rbx2exe-rbxl-*.rbxl")
		if err != nil {
			return fmt.Errorf("create RBXL normalization file: %w", err)
		}
		zstdChunks, normalizeErr := normalizeRBXLZstd(input, normalizedFile)
		if normalizeErr != nil {
			name := normalizedFile.Name()
			_ = normalizedFile.Close()
			_ = os.Remove(name)
			return fmt.Errorf("normalize RBXL compression: %w", normalizeErr)
		}
		if zstdChunks > 0 {
			if _, err := normalizedFile.Seek(0, io.SeekStart); err != nil {
				name := normalizedFile.Name()
				_ = normalizedFile.Close()
				_ = os.Remove(name)
				return fmt.Errorf("rewind normalized RBXL: %w", err)
			}
			decoderInput = normalizedFile
			defer func() {
				name := normalizedFile.Name()
				_ = normalizedFile.Close()
				_ = os.Remove(name)
			}()
			fmt.Fprintf(os.Stderr, "RBXL: decompressed %d Zstandard-compressed chunk(s).\n", zstdChunks)
		} else {
			name := normalizedFile.Name()
			_ = normalizedFile.Close()
			_ = os.Remove(name)
			if _, err := input.Seek(0, io.SeekStart); err != nil {
				return fmt.Errorf("rewind original RBXL: %w", err)
			}
		}
	}

	var root *rbxfile.Root
	var warnings error
	if inputExt == ".rbxl" {
		root, warnings, err = (rbxl.Decoder{Mode: rbxl.Place}).Decode(decoderInput)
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

	credential := strings.TrimSpace(os.Getenv("RBX2EXE_ROBLOX_API_KEY"))
	useOAuth := false
	if credential == "" {
		token, authErr := getOAuthAccessToken()
		if authErr == nil {
			credential = token
			useOAuth = true
		} else {
			fmt.Fprintf(os.Stderr,
				"No Roblox cloud authorization: %v. Local Assets were copied; cloud asset IDs remain unchanged.\n",
				authErr)
		}
	}
	if credential != "" {
		downloaded, failed := collectAndDownloadAssets(root, assetsDir, credential, useOAuth)
		method := "API key"
		if useOAuth {
			method = "Roblox OAuth"
		}
		fmt.Fprintf(os.Stderr,
			"Asset cache (%s): %d downloaded, %d unavailable or not authorized.\n",
			method, downloaded, failed)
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


// normalizeRBXLZstd rewrites Zstandard-compressed RBXL chunks as uncompressed
// chunks. Existing LZ4-compressed and already-uncompressed chunks are copied
// unchanged, allowing the legacy rbxfile decoder to parse the resulting file.
func normalizeRBXLZstd(input io.Reader, output io.Writer) (int, error) {
	fileMagic := []byte("<roblox!")
	var signature [8]byte
	if _, err := io.ReadFull(input, signature[:]); err != nil {
		return 0, fmt.Errorf("read file signature: %w", err)
	}
	if !bytes.Equal(signature[:], fileMagic) {
		if _, err := output.Write(signature[:]); err != nil {
			return 0, err
		}
		_, err := io.Copy(output, input)
		return 0, err
	}

	var restOfHeader [24]byte
	if _, err := io.ReadFull(input, restOfHeader[:]); err != nil {
		return 0, fmt.Errorf("read 32-byte RBXL header: %w", err)
	}
	if _, err := output.Write(signature[:]); err != nil {
		return 0, err
	}
	if _, err := output.Write(restOfHeader[:]); err != nil {
		return 0, err
	}

	zstdMagic := []byte{0x28, 0xB5, 0x2F, 0xFD}
	zstdChunks := 0
	offset := int64(32)

	for {
		var chunkHeader [16]byte
		n, err := io.ReadFull(input, chunkHeader[:])
		if err == io.EOF && n == 0 {
			break
		}
		if err != nil {
			return zstdChunks, fmt.Errorf("read chunk header at byte %d: %w", offset, err)
		}

		chunkName := string(chunkHeader[:4])
		compressedLength := binary.LittleEndian.Uint32(chunkHeader[4:8])
		uncompressedLength := binary.LittleEndian.Uint32(chunkHeader[8:12])

		if compressedLength == 0 {
			if _, err := output.Write(chunkHeader[:]); err != nil {
				return zstdChunks, err
			}
			if _, err := io.CopyN(output, input, int64(uncompressedLength)); err != nil {
				return zstdChunks, fmt.Errorf("copy uncompressed %q chunk at byte %d: %w", chunkName, offset, err)
			}
			offset += 16 + int64(uncompressedLength)
			continue
		}

		prefixLength := int64(4)
		if int64(compressedLength) < prefixLength {
			prefixLength = int64(compressedLength)
		}
		var prefix [4]byte
		if _, err := io.ReadFull(input, prefix[:int(prefixLength)]); err != nil {
			return zstdChunks, fmt.Errorf("read compressed %q chunk prefix at byte %d: %w", chunkName, offset, err)
		}

		isZSTD := prefixLength == 4 && bytes.Equal(prefix[:], zstdMagic)
		if !isZSTD {
			if _, err := output.Write(chunkHeader[:]); err != nil {
				return zstdChunks, err
			}
			if _, err := output.Write(prefix[:int(prefixLength)]); err != nil {
				return zstdChunks, err
			}
			remaining := int64(compressedLength) - prefixLength
			if _, err := io.CopyN(output, input, remaining); err != nil {
				return zstdChunks, fmt.Errorf("copy LZ4 %q chunk at byte %d: %w", chunkName, offset, err)
			}
			offset += 16 + int64(compressedLength)
			continue
		}

		// A zero compressed length tells rbxfile that the bytes are already
		// decompressed. The uncompressed length field remains unchanged.
		normalizedHeader := chunkHeader
		binary.LittleEndian.PutUint32(normalizedHeader[4:8], 0)
		if _, err := output.Write(normalizedHeader[:]); err != nil {
			return zstdChunks, err
		}

		remaining := &io.LimitedReader{
			R: input,
			N: int64(compressedLength) - prefixLength,
		}
		frame := io.MultiReader(bytes.NewReader(prefix[:int(prefixLength)]), remaining)
		decoder, err := zstd.NewReader(frame, zstd.WithDecoderConcurrency(1))
		if err != nil {
			return zstdChunks, fmt.Errorf("initialize Zstandard decoder for %q chunk at byte %d: %w", chunkName, offset, err)
		}
		written, decodeErr := io.Copy(output, decoder)
		decoder.Close()
		if decodeErr != nil {
			return zstdChunks, fmt.Errorf("decompress Zstandard %q chunk at byte %d: %w", chunkName, offset, decodeErr)
		}
		if written != int64(uncompressedLength) {
			return zstdChunks, fmt.Errorf(
				"Zstandard %q chunk at byte %d expanded to %d bytes; header declares %d",
				chunkName, offset, written, uncompressedLength,
			)
		}
		if _, err := io.Copy(io.Discard, remaining); err != nil {
			return zstdChunks, fmt.Errorf("finish reading Zstandard %q chunk at byte %d: %w", chunkName, offset, err)
		}

		zstdChunks++
		offset += 16 + int64(compressedLength)
	}

	return zstdChunks, nil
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

func collectAndDownloadAssets(root *rbxfile.Root, assetsDir, credential string, useOAuth bool) (downloaded, failed int) {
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
				relativePath, err = downloadAsset(client, credential, useOAuth, assetID, assetsDir)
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


func getOAuthAccessToken() (string, error) {
	executable, err := os.Executable()
	if err != nil {
		return "", fmt.Errorf("cannot locate the Roblox OAuth helper: %w", err)
	}
	helper := filepath.Join(filepath.Dir(executable), "RBX2EXEAuth.exe")
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	command := exec.CommandContext(ctx, helper, "--token")
	output, err := command.Output()
	if err != nil {
		detail := ""
		if exitError, ok := err.(*exec.ExitError); ok {
			detail = strings.TrimSpace(string(exitError.Stderr))
		}
		if detail != "" {
			return "", fmt.Errorf("Roblox login is missing or expired: %s", detail)
		}
		return "", fmt.Errorf("Roblox login is missing or expired: %w", err)
	}
	token := strings.TrimSpace(string(output))
	if token == "" {
		return "", fmt.Errorf("Roblox OAuth helper returned an empty access token")
	}
	return token, nil
}

func downloadAsset(client *http.Client, credential string, useOAuth bool, assetID, assetsDir string) (string, error) {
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
	if useOAuth {
		request.Header.Set("Authorization", "Bearer "+credential)
	} else {
		request.Header.Set("x-api-key", credential)
	}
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
