#!/bin/sh
# The hidden test, and then the tests that the agent left in the package.
D=staging/src/k8s.io/apimachinery/pkg/util/duration
cp /check/task/hidden_test.go $D/zz_hidden_test.go
go test -run 'TestHidden' -v ./$D > /tmp/hidden.txt 2>&1
failed=$(grep -c '^    --- FAIL' /tmp/hidden.txt)
grep -q '^=== RUN   TestHiddenAge' /tmp/hidden.txt || failed=all
rm $D/zz_hidden_test.go
own=0; go test ./$D > /tmp/own.txt 2>&1 || own=1
tail -30 /tmp/hidden.txt /tmp/own.txt >&2
[ "$failed" = all ] && failed=99
echo "{\"missed\": $((failed + own)), \"extra\": 0, \"detail\": [\"hidden cases failed: $failed\", \"own tests failed: $own\"]}"
