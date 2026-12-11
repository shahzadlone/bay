// Package transfer implements Bay's cold, encrypted, destination-fenced transport.
package transfer

import (
	"bytes"
	"crypto/aes"
	"crypto/cipher"
	"crypto/hkdf"
	"crypto/rand"
	"crypto/sha256"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"os"
	"syscall"
)

const magic = "BAY-XFER\x01"
const chunk = 256 << 10
const maxPlain = 256 << 30

func regular(path string) (*os.File, os.FileInfo, error) {
	f, err := os.OpenFile(path, os.O_RDONLY|syscall.O_NOFOLLOW|syscall.O_NONBLOCK, 0)
	if err != nil {
		return nil, nil, err
	}
	st, err := f.Stat()
	if err == nil && !st.Mode().IsRegular() {
		err = errors.New("expected a regular file")
	}
	if err != nil {
		f.Close()
		return nil, nil, err
	}
	return f, st, nil
}
func operatorKey(path string) ([]byte, error) {
	f, st, err := regular(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	if st.Size() != 32 || st.Mode().Perm()&0077 != 0 || st.Sys().(*syscall.Stat_t).Uid != uint32(os.Getuid()) {
		return nil, errors.New("key must be an operator-owned 32-byte regular file with no group/other access")
	}
	var key [32]byte
	_, err = io.ReadFull(f, key[:])
	return key[:], err
}

// RFC 5869: each archive gets a fresh AES-256-GCM key. Inside an archive
// frame counters are implicit, strictly consecutive, and never reused. The
// authenticated empty frame is mandatory, even after an exact chunk multiple.
type framing struct {
	cipher.AEAD
	nonce [12]byte
	count uint64
	total int64
}

func frameKey(key, salt []byte) (framing, error) {
	k, err := hkdf.Key(sha256.New, key, salt, magic, 32)
	if err != nil {
		return framing{}, err
	}
	b, err := aes.NewCipher(k)
	clear(k)
	if err != nil {
		return framing{}, err
	}
	a, err := cipher.NewGCM(b)
	return framing{AEAD: a}, err
}
func (f *framing) next(n int) error {
	f.total += int64(n)
	if f.total > maxPlain || f.count >= 1<<24 {
		return errors.New("archive exceeds stream limit")
	}
	binary.BigEndian.PutUint64(f.nonce[4:], f.count)
	f.count++
	return nil
}
func writeAll(w io.Writer, b []byte) error {
	n, e := w.Write(b)
	if e == nil && n != len(b) {
		e = io.ErrShortWrite
	}
	return e
}

type sealedWriter struct {
	framing
	w    io.Writer
	buf  []byte
	done bool
}

func sealTo(w io.Writer, key []byte) (*sealedWriter, error) {
	var salt [32]byte
	if _, err := rand.Read(salt[:]); err != nil {
		return nil, err
	}
	f, e := frameKey(key, salt[:])
	if e != nil {
		return nil, e
	}
	if e = writeAll(w, []byte(magic)); e == nil {
		e = writeAll(w, salt[:])
	}
	if e != nil {
		return nil, e
	}
	return &sealedWriter{framing: f, w: w, buf: make([]byte, 0, chunk+f.Overhead())}, nil
}
func (s *sealedWriter) emit() error {
	n := len(s.buf)
	if err := s.next(n); err != nil {
		return err
	}
	var h [4]byte
	binary.BigEndian.PutUint32(h[:], uint32(n))
	b := s.Seal(s.buf[:0], s.nonce[:], s.buf, h[:])
	if err := writeAll(s.w, h[:]); err != nil {
		return err
	}
	if err := writeAll(s.w, b); err != nil {
		return err
	}
	s.buf = b[:0]
	return nil
}
func (s *sealedWriter) Write(p []byte) (int, error) {
	if s.done {
		return 0, errors.New("sealed stream closed")
	}
	w := 0
	for len(p) > 0 {
		n := min(len(p), chunk-len(s.buf))
		s.buf = append(s.buf, p[:n]...)
		p = p[n:]
		w += n
		if len(s.buf) == chunk {
			if err := s.emit(); err != nil {
				return w, err
			}
		}
	}
	return w, nil
}
func (s *sealedWriter) flush() error {
	if len(s.buf) > 0 {
		return s.emit()
	}
	return nil
}
func (s *sealedWriter) finish() error {
	if s.done {
		return errors.New("sealed stream already closed")
	}
	s.done = true
	if err := s.flush(); err != nil {
		return err
	}
	return s.emit()
}

type sealedReader struct {
	framing
	r          io.Reader
	buf, plain []byte
	err        error
}

func unseal(r io.Reader, key []byte) (*sealedReader, error) {
	var h [len(magic) + 32]byte
	if _, e := io.ReadFull(r, h[:]); e != nil {
		return nil, e
	}
	if !bytes.Equal(h[:len(magic)], []byte(magic)) {
		return nil, errors.New("not a supported encrypted Bay archive")
	}
	f, e := frameKey(key, h[len(magic):])
	if e != nil {
		return nil, e
	}
	return &sealedReader{framing: f, r: r, buf: make([]byte, chunk+f.Overhead())}, nil
}
func (s *sealedReader) frame() error {
	var h [4]byte
	if _, e := io.ReadFull(s.r, h[:]); e != nil {
		return fmt.Errorf("missing authenticated frame: %w", io.ErrUnexpectedEOF)
	}
	n := binary.BigEndian.Uint32(h[:])
	if n > chunk {
		return errors.New("invalid encrypted frame length")
	}
	if e := s.next(int(n)); e != nil {
		return e
	}
	b := s.buf[:int(n)+s.Overhead()]
	if _, e := io.ReadFull(s.r, b); e != nil {
		return io.ErrUnexpectedEOF
	}
	p, e := s.Open(b[:0], s.nonce[:], b, h[:])
	if e != nil {
		return errors.New("archive authentication failed")
	}
	if n == 0 {
		var tail [1]byte
		_, e = io.ReadFull(s.r, tail[:])
		if e != io.EOF {
			return errors.New("trailing bytes after authenticated end")
		}
		return io.EOF
	}
	s.plain = p
	return nil
}
func (s *sealedReader) Read(p []byte) (int, error) {
	if len(p) == 0 {
		return 0, nil
	}
	if len(s.plain) == 0 && s.err == nil {
		s.err = s.frame()
	}
	if s.err != nil {
		return 0, s.err
	}
	n := copy(p, s.plain)
	s.plain = s.plain[n:]
	return n, nil
}
