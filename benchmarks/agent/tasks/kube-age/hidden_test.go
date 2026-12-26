package duration

import (
	"testing"
	"time"
)

func TestHiddenAge(t *testing.T) {
	const day, year = 24 * time.Hour, 365 * 24 * time.Hour
	for d, want := range map[time.Duration]string{
		-5 * time.Second:             "<invalid>",
		90 * time.Second:             "90s",
		2*time.Hour + 5*time.Minute:  "125m",
		3*time.Hour + 5*time.Minute:  "3h5m",
		3*day + 4*time.Hour:          "3d4h",
		400 * day:                    "400d",
		2*year - time.Second:         "729d",
		2 * year:                     "2y",
		2*year + 45*day:              "2y45d",
		3*year - time.Second:         "2y364d",
		3 * year:                     "3y",
		3*year + day:                 "3y",
		5*year + 123*day:             "5y",
		8*year - time.Second:         "7y",
		8*year + 200*day:             "8y",
	} {
		t.Run(d.String(), func(t *testing.T) {
			if got := HumanDuration(d); got != want {
				t.Errorf("HumanDuration(%v) = %s, want %s", d, got, want)
			}
		})
	}
	t.Run("short", func(t *testing.T) {
		if got := ShortHumanDuration(2*year + 45*day); got != "2y" {
			t.Errorf("ShortHumanDuration = %s, want 2y", got)
		}
	})
}
