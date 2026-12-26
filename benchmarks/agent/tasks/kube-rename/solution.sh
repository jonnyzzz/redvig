# The places that go/types found. The changed code must compile, tests included.
while IFS=: read -r file line column; do
  sed -i "${line}s/^\(.\{$((column - 1))\}\)AssumePod/\1AssumePodOnNode/" "$file"
done < /places.txt
go vet ./pkg/scheduler/backend/cache/... ./pkg/scheduler
