package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/robloxapi/rbxfile/rbxl"
	"github.com/robloxapi/rbxfile/rbxlx"
)

func run(args []string) error {
	if len(args) != 3 {
		return fmt.Errorf("usage: RBX2RBXLX.exe <input.rbxl> <output.rbxlx>")
	}
	inputPath, outputPath := args[1], args[2]
	if strings.EqualFold(filepath.Ext(inputPath), ".rbxlx") {
		return fmt.Errorf("input is already XML; choose a binary .rbxl file")
	}
	if !strings.EqualFold(filepath.Ext(inputPath), ".rbxl") {
		return fmt.Errorf("unsupported input extension %q; expected .rbxl", filepath.Ext(inputPath))
	}
	if !strings.EqualFold(filepath.Ext(outputPath), ".rbxlx") {
		return fmt.Errorf("output must use the .rbxlx extension")
	}

	input, err := os.Open(inputPath)
	if err != nil {
		return fmt.Errorf("open input: %w", err)
	}
	defer input.Close()

	root, warnings, err := (rbxl.Decoder{Mode: rbxl.Place}).Decode(input)
	if warnings != nil {
		fmt.Fprintf(os.Stderr, "RBXL decoder warning: %v\n", warnings)
	}
	if err != nil {
		return fmt.Errorf("decode RBXL: %w", err)
	}

	output, err := os.Create(outputPath)
	if err != nil {
		return fmt.Errorf("create output: %w", err)
	}
	keepOutput := false
	defer func() {
		output.Close()
		if !keepOutput {
			os.Remove(outputPath)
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
	fmt.Printf("Converted %s -> %s (%d root instance(s))\n",
		inputPath, outputPath, len(root.Instances))
	return nil
}

func main() {
	if err := run(os.Args); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
