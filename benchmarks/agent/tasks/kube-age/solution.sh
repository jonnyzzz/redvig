cd staging/src/k8s.io/apimachinery/pkg/util/duration
sed -i 's/hours < 24\*365\*8/hours < 24*365*3/' duration.go
sed -i 's/{d: 8\*365\*24\*time.Hour - time.Millisecond, want: "7y364d"}/{d: 8*365*24*time.Hour - time.Millisecond, want: "7y"}/' duration_test.go
