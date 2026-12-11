package msb

import "testing"

// Native snapshots do not populate size_mib on the child configuration. A
// restored large disk must retain its verified capacity for the next start.
func TestInspectedCapacity(t *testing.T) {
	legacy, large := 2048, 8192
	for _, tc := range []struct {
		name, kind string
		size       *int
		labels     map[string]string
		want       int
	}{
		{"legacy created", "managed", &legacy, nil, 2},
		{"legacy restored", "managed", nil, nil, 2},
		{"eight GiB restored", "managed", nil, map[string]string{"bay.disk-gib": "8"}, 8},
		{"native size conflicts", "managed", &large, map[string]string{"bay.disk-gib": "4"}, 0},
		{"damaged capacity label", "managed", nil, map[string]string{"bay.disk-gib": "0"}, 0},
		{"external disk", "file", nil, nil, 0},
	} {
		t.Run(tc.name, func(t *testing.T) {
			got, e := inspectedCapacity(tc.kind, tc.size, tc.labels)
			if tc.want == 0 {
				if e == nil {
					t.Fatalf("unsafe admission: %d", got)
				}
				return
			}
			if e != nil || got != tc.want {
				t.Fatalf("got %d (%v), want %d", got, e, tc.want)
			}
		})
	}
}
