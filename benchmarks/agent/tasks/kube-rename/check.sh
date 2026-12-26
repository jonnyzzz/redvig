#!/bin/sh
exec env GOFLAGS= go run /check/checks/gorename.go AssumePodOnNode /check/task/places.txt
