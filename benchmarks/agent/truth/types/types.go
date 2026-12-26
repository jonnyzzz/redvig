// Truths for Go that need types: uses of a method, resolved by go/types, with the tests of each package.
//
//	types PACKAGE TYPE METHOD PATTERN...   PATH:LINE:COLUMN of each identifier that names the method TYPE.METHOD,
//	                                       or the method of a type that implements the interface TYPE
package main

import (
	"fmt"
	"go/token"
	"go/types"
	"os"
	"path/filepath"
	"sort"

	"golang.org/x/tools/go/packages"
)

func main() {
	pkg, typ, method, patterns := os.Args[1], os.Args[2], os.Args[3], os.Args[4:]
	fset := token.NewFileSet()
	loaded, err := packages.Load(&packages.Config{Fset: fset, Tests: true,
		Mode: packages.NeedName | packages.NeedFiles | packages.NeedSyntax | packages.NeedTypes | packages.NeedTypesInfo |
			packages.NeedImports | packages.NeedExportFile}, patterns...)
	if err != nil {
		panic(err)
	}
	if packages.PrintErrors(loaded) > 0 {
		os.Exit(1)
	}
	wd, _ := os.Getwd()
	seen := map[string]bool{}
	for _, p := range loaded {
		iface := lookup(p.Types, pkg, typ, map[*types.Package]bool{})
		if iface == nil {
			continue
		}
		visit := func(pos token.Pos, o types.Object) {
			f, ok := o.(*types.Func)
			if !ok || f.Name() != method {
				return
			}
			recv := f.Type().(*types.Signature).Recv()
			position := fset.Position(pos)
			name, _ := filepath.Rel(wd, position.Filename)
			place := fmt.Sprintf("%s:%d:%d", name, position.Line, position.Column)
			if recv == nil || !belongs(recv.Type(), iface) {
				fmt.Fprintln(os.Stderr, "another:", place, f.FullName())
				return
			}
			seen[place] = true
		}
		for id, o := range p.TypesInfo.Uses {
			visit(id.Pos(), o)
		}
		for id, o := range p.TypesInfo.Defs {
			if o != nil {
				visit(id.Pos(), o)
			}
		}
	}
	var all []string
	for s := range seen {
		all = append(all, s)
	}
	sort.Strings(all)
	for _, s := range all {
		fmt.Println(s)
	}
}

func belongs(t types.Type, want types.Type) bool {
	if types.Identical(t, want) {
		return true
	}
	i, ok := want.Underlying().(*types.Interface)
	return ok && (types.Implements(t, i) || types.Implements(types.NewPointer(t), i))
}

func lookup(p *types.Package, path, name string, seen map[*types.Package]bool) types.Type {
	if p == nil || seen[p] {
		return nil
	}
	seen[p] = true
	if p.Path() == path {
		if o := p.Scope().Lookup(name); o != nil {
			return o.Type()
		}
	}
	for _, i := range p.Imports() {
		if t := lookup(i, path, name, seen); t != nil {
			return t
		}
	}
	return nil
}
