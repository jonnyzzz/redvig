#!/bin/sh
# The parser has no dependencies: compile it alone, and ask it.
mkdir -p /tmp/classes
if ! javac -d /tmp/classes common/src/main/java/org/keycloak/common/util/DurationConverter.java /check/task/Hidden.java >&2; then
  echo '{"missed": 99, "extra": 0, "detail": ["does not compile"]}'
  exit
fi
tests=$(git diff --name-only HEAD | grep -c 'src/test/')
java -cp /tmp/classes Hidden "$tests"
