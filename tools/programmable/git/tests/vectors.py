"""Independent reader for the four fixed lab vectors, not arbitrary user input."""
import hashlib
import json
from pathlib import Path
import sys


def vector(fmt, profile):
    if fmt not in ('sha1', 'sha256') or profile not in ('repository', 'workspace'):
        raise ValueError('unsupported Git vector')
    objects = {}

    def store(kind, body):
        header = f'{kind} {len(body)}\0'.encode()
        oid = hashlib.new(fmt, header + body).hexdigest()
        objects[oid] = dict(oid=oid, kind=kind, data=body.hex())
        return oid

    # Construct the object closure without Git, a source repo or Rust code.
    name = b'note-\xff'
    blob = store('blob', b'base\n')
    tree = store('tree', b'100644 ' + name + b'\0' + bytes.fromhex(blob))
    author = 'Lab <lab@example.invalid> 1700000000 +0000'
    commit = store('commit', (
        f'tree {tree}\nauthor {author}\ncommitter {author}\n\nroot\n'
    ).encode())
    tag = store('tag', (
        f'object {commit}\ntype commit\ntag v1\ntagger {author}\n\none\n'
    ).encode())
    head = 'refs/heads/main'
    index, work = [], []
    if profile == 'workspace':
        staged = store('blob', b'\x00\xffstage')
        index.append(dict(path=name.hex(), mode='100755', oid=staged))
        work.append(dict(path=name.hex(), scope='tracked', state=dict(
            kind='file', mode=0o640, data=b'\x00\xffwork'.hex())))
    return dict(version='bay.bwf.git.lab.1', profile=profile, format=fmt,
                head=head, refs={head: commit, 'refs/tags/v1': tag},
                objects=[objects[k] for k in sorted(objects)], index=index, work=work)


def check(fmt, profile, path):
    expected = vector(fmt, profile)
    raw = path.read_bytes()
    # Compare exact decoded values as well as canonical bytes: Python's
    # decoder by itself accepts duplicate fields and alternate spellings.
    if json.loads(raw) != expected or json.dumps(expected, separators=(',', ':')).encode() != raw:
        raise ValueError('not the selected fixed Git inventory')
    print(hashlib.sha256(raw).hexdigest())


if __name__ == '__main__':
    check(sys.argv[1], sys.argv[2], Path(sys.argv[3]))
