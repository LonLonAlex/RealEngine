package main

import (
	"bytes"
	"encoding/binary"
	"testing"

	"github.com/klauspost/compress/zstd"
)

func TestNormalizeRBXLZstdChunks(t *testing.T) {
	payload := []byte("Roblox test chunk payload with Zstandard compression.")
	encoder, err := zstd.NewWriter(nil)
	if err != nil {
		t.Fatalf("create Zstandard encoder: %v", err)
	}
	compressed := encoder.EncodeAll(payload, nil)
	encoder.Close()

	var input bytes.Buffer
	header := make([]byte, 32)
	copy(header[:8], []byte("<roblox!"))
	copy(header[8:14], []byte{0x89, 0xFF, 0x0D, 0x0A, 0x1A, 0x0A})
	binary.LittleEndian.PutUint16(header[14:16], 0)
	input.Write(header)

	chunkHeader := make([]byte, 16)
	copy(chunkHeader[:4], []byte("TEST"))
	binary.LittleEndian.PutUint32(chunkHeader[4:8], uint32(len(compressed)))
	binary.LittleEndian.PutUint32(chunkHeader[8:12], uint32(len(payload)))
	input.Write(chunkHeader)
	input.Write(compressed)

	endHeader := make([]byte, 16)
	copy(endHeader[:4], []byte{'E', 'N', 'D', 0})
	binary.LittleEndian.PutUint32(endHeader[8:12], 9)
	input.Write(endHeader)
	input.Write([]byte("</roblox>"))

	var output bytes.Buffer
	chunks, err := normalizeRBXLZstd(&input, &output)
	if err != nil {
		t.Fatalf("normalize RBXL: %v", err)
	}
	if chunks != 1 {
		t.Fatalf("expected 1 Zstandard chunk, got %d", chunks)
	}

	got := output.Bytes()
	if len(got) != 32+16+len(payload)+16+9 {
		t.Fatalf("unexpected normalized file length: %d", len(got))
	}
	if compressedLength := binary.LittleEndian.Uint32(got[36:40]); compressedLength != 0 {
		t.Fatalf("expected normalized compressed length 0, got %d", compressedLength)
	}
	if uncompressedLength := binary.LittleEndian.Uint32(got[40:44]); uncompressedLength != uint32(len(payload)) {
		t.Fatalf("unexpected uncompressed length: %d", uncompressedLength)
	}
	if !bytes.Equal(got[48:48+len(payload)], payload) {
		t.Fatal("normalized chunk payload does not match the original")
	}
}

func TestNormalizeRBXLLeavesXMLUntouched(t *testing.T) {
	xml := []byte("<?xml version=\"1.0\"?><roblox></roblox>")
	var output bytes.Buffer
	chunks, err := normalizeRBXLZstd(bytes.NewReader(xml), &output)
	if err != nil {
		t.Fatalf("normalize XML: %v", err)
	}
	if chunks != 0 {
		t.Fatalf("expected no Zstandard chunks for XML, got %d", chunks)
	}
	if !bytes.Equal(output.Bytes(), xml) {
		t.Fatal("XML input changed during normalization")
	}
}
