// Checks a rename in Go: gorename NEW PLACES, in the changed working tree.
//
// PLACES has PATH:LINE:COLUMN of each identifier to rename in the commit. The tokens of all changed files, and of
// all files with a place, are compared with the commit; comments and the text of strings do not count.
// Prints one JSON line: missed places, and the number of files with any other change.
package main

import (
	"encoding/json"
	"fmt"
	"go/scanner"
	"go/token"
	"os"
	"os/exec"
	"sort"
	"strings"
)

type tok struct {
	text, place string
}

func tokens(name string, src []byte) (out []tok) {
	fset := token.NewFileSet()
	file := fset.AddFile(name, -1, len(src))
	var s scanner.Scanner
	s.Init(file, src, nil, 0)
	for {
		pos, t, lit := s.Scan()
		if t == token.EOF {
			return
		}
		text := t.String()
		if t == token.SEMICOLON {
			continue
		}
		if t.IsLiteral() && t != token.STRING {
			text = lit
		}
		p := fset.Position(pos)
		out = append(out, tok{text, fmt.Sprintf("%s:%d:%d", name, p.Line, p.Column)})
	}
}

func main() {
	name := os.Args[1]
	list, _ := os.ReadFile(os.Args[2])
	places, files := map[string]bool{}, map[string]bool{}
	for _, p := range strings.Fields(string(list)) {
		places[p] = true
		files[p[:strings.Index(p, ":")]] = true
	}
	changed, _ := exec.Command("git", "diff", "--name-only", "HEAD").Output()
	for _, f := range strings.Fields(string(changed)) {
		files[f] = true
	}
	missed, extra, detail := 0, 0, []string{}
	var names []string
	for f := range files {
		names = append(names, f)
	}
	sort.Strings(names)
	for _, f := range names {
		if !strings.HasSuffix(f, ".go") {
			extra++
			detail = append(detail, "another change in "+f)
			continue
		}
		before, _ := exec.Command("git", "show", "HEAD:"+f).Output()
		now, _ := os.ReadFile(f)
		a, b := tokens(f, before), tokens(f, now)
		other := len(a) != len(b)
		if other {
			// Tokens came or went: count the places by number.
			want, got := 0, 0
			for _, t := range a {
				if places[t.place] {
					want++
				}
			}
			for _, t := range b {
				if t.text == name {
					got++
				}
			}
			if got < want {
				missed += want - got
			}
		} else {
			for i := range a {
				switch {
				case places[a[i].place]:
					if b[i].text != name {
						missed++
						detail = append(detail, "missed "+a[i].place)
					}
				case a[i].text != b[i].text:
					other = true
					detail = append(detail, "changed "+a[i].place)
				}
			}
		}
		if other {
			extra++
			detail = append(detail, "another change in "+f)
		}
	}
	out, _ := json.Marshal(map[string]any{"missed": missed, "extra": extra, "detail": detail})
	fmt.Println(string(out))
}
