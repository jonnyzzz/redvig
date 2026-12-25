// Package shop is a sample.
package shop

import (
	"context"
	store "example.org/shop/pkg/store"
	. "strings"
)

const Limit, rest = 10, 2

const (
	Red Color = iota
	green
)

var (
	Total, count int
	handler      = func(n int) int { return n + count }
)

type Color int
type Items = []Item

type Item struct {
	*store.Base
	Named
	Name, note string `json:"name"`
	next       *Item
	open       func(mode int) error
}

type Named interface {
	fmtStringer
	Title(short bool) string
	hide()
}

type List[T Named] struct{ all []T }

func New(name string, more ...int) (item *Item, err error) {
	const local = 1
	var total = Limit
	first, _ := store.Open(name)
	for i, m := range more {
		total += i + m + local
	}
	if x := size(first); x > total {
		return &Item{Name: name, next: item}, nil
	}
	switch v := any(first).(type) {
	case *Item:
		return v, nil
	}
	return nil, err
}

func (i *Item) Title(short bool) string {
	type inner struct{ a int }
	go i.hide()
	return ToUpper(i.Name)
}

func (l List[T]) size() int { return len(l.all) }

func broken( {
}

func Last(ctx context.Context) {}
