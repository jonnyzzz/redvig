// Truths for Go that need only the syntax: go/parser over the files that Git has, whatever their build tags.
//
//	syntax imports PATH            files that import PATH
//	syntax eof DIR...              comparisons of anything with io.EOF by == or != (also as a case)
//	syntax calls NAME              calls x.NAME(...) in production code, where x is no package
package main

import (
	"fmt"
	"go/ast"
	"go/parser"
	"go/token"
	"os"
	"os/exec"
	"strconv"
	"strings"
)

func isEOF(e ast.Expr) bool {
	if p, ok := e.(*ast.ParenExpr); ok {
		return isEOF(p.X)
	}
	s, ok := e.(*ast.SelectorExpr)
	if !ok || s.Sel.Name != "EOF" {
		return false
	}
	x, ok := s.X.(*ast.Ident)
	return ok && x.Name == "io"
}

func main() {
	mode, args := os.Args[1], os.Args[2:]
	ls := []string{"ls-files", "--"}
	if mode == "eof" {
		for _, d := range args {
			ls = append(ls, d+"/*.go")
		}
	} else {
		ls = append(ls, "*.go", ":!vendor")
	}
	out, err := exec.Command("git", ls...).Output()
	if err != nil {
		panic(err)
	}
	for _, name := range strings.Fields(string(out)) {
		if i, err := os.Lstat(name); err != nil || !i.Mode().IsRegular() {
			continue
		}
		fset := token.NewFileSet()
		file, err := parser.ParseFile(fset, name, nil, 0)
		if err != nil {
			fmt.Fprintln(os.Stderr, "not parsed:", err)
			if file == nil {
				continue
			}
		}
		at := func(p token.Pos) { fmt.Printf("%s:%d\n", name, fset.Position(p).Line) }
		packages := map[string]bool{}
		for _, i := range file.Imports {
			path, _ := strconv.Unquote(i.Path.Value)
			if mode == "imports" && path == args[0] {
				fmt.Println(name)
			}
			if i.Name != nil {
				packages[i.Name.Name] = true
			} else {
				packages[path[strings.LastIndex(path, "/")+1:]] = true
			}
		}
		if mode == "calls" && (strings.HasSuffix(name, "_test.go") || strings.Contains(name, "/testing/") || strings.HasPrefix(name, "test/")) {
			continue
		}
		ast.Inspect(file, func(n ast.Node) bool {
			switch n := n.(type) {
			case *ast.BinaryExpr:
				if mode == "eof" && (n.Op == token.EQL || n.Op == token.NEQ) && (isEOF(n.X) || isEOF(n.Y)) {
					at(n.OpPos)
				}
			case *ast.CaseClause:
				for _, e := range n.List {
					if mode == "eof" && isEOF(e) {
						at(e.Pos())
					}
				}
			case *ast.CallExpr:
				if s, ok := n.Fun.(*ast.SelectorExpr); ok && mode == "calls" && s.Sel.Name == args[0] {
					if x, ok := s.X.(*ast.Ident); ok && packages[x.Name] {
						fmt.Fprintf(os.Stderr, "a package function: %s:%d\n", name, fset.Position(s.Sel.Pos()).Line)
						return true
					}
					at(s.Sel.Pos())
				}
			}
			return true
		})
	}
}
