package policy

import (
	"bytes"
	"encoding/binary"
	"net"
	"testing"
)

// Local fixture named proof.example. Never forward DNS or consult the machine's resolver.
func dnsWitness(t *testing.T) string {
	t.Helper()
	conn, e := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1)})
	if e != nil {
		t.Fatal(e)
	}
	done := make(chan struct{})
	t.Cleanup(func() { conn.Close(); <-done })
	go func() {
		defer close(done)
		buf := make([]byte, 4096)
		const name = "\x05proof\x07example\x00"
		end := 12 + len(name) + 4
		for {
			n, peer, err := conn.ReadFromUDP(buf)
			if err != nil {
				return
			}
			if n < end || !bytes.Equal(buf[12:end-4], []byte(name)) {
				continue
			}
			typ := binary.BigEndian.Uint16(buf[end-4:])
			answer := []byte(nil)
			if typ == 1 {
				answer = []byte{0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 5, 0, 4, 192, 0, 2, 91}
			}
			binary.BigEndian.PutUint16(buf[2:], 0x8180)
			clear(buf[6:12])
			if len(answer) > 0 {
				buf[7] = 1
			}
			copy(buf[end:], answer)
			conn.WriteToUDP(buf[:end+len(answer)], peer)
		}
	}()
	return conn.LocalAddr().String()
}
