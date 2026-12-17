"""Independent, data-only reader for the closed JS lab profile. No filesystem effects."""
import hashlib
import json
import re

PATHS = ('src/main.js', 'tests/basic.json')
DIGEST = re.compile(r'sha256:[0-9a-f]{64}')
REFS = ('source_digest', 'artifact_digest', 'archive_digest', 'receipt_id')


def fields(value, names):
    if not isinstance(value, dict) or tuple(value) != names:
        raise ValueError('invalid BWF field layout')


def read_source(raw, pin):
    if len(raw) > 1 << 20 or hashlib.sha256(raw).hexdigest() != pin:
        raise ValueError('invalid envelope size or digest')
    try:
        record = json.loads(raw.decode('utf-8'))
    except RecursionError as exc:
        raise ValueError('excessive BWF nesting') from exc
    fields(record, ('version', 'kind', 'id', 'spec', 'requirements', 'files', 'evidence'))
    if (record['version'] != 'bay.bwf.plugin-js.1' or record['kind'] != 'plugin'
            or record['id'] != 'bayapp' or record['spec'] != {'language': 'js'}
            or record['requirements'] != ['managed-only', 'no-install']):
        raise ValueError('unsupported BWF profile')
    entries = record['files']
    if not isinstance(entries, list) or len(entries) != len(PATHS):
        raise ValueError('invalid BWF inventory')
    for path, entry in zip(PATHS, entries, strict=True):
        fields(entry, ('path', 'bytes', 'digest', 'text'))
        if entry['path'] != path or type(entry['bytes']) is not int or not isinstance(entry['text'], str):
            raise ValueError('invalid BWF file declaration')
        data = entry['text'].encode()
        if (len(data) != entry['bytes'] or len(data) > 65536 or b'\0' in data
                or entry['digest'] != 'sha256:' + hashlib.sha256(data).hexdigest()):
            raise ValueError('invalid BWF file contents')
    refs = record['evidence']
    fields(refs, ('issuer', *REFS))
    if (not all(isinstance(value, str) for value in refs.values())
            or not re.fullmatch(r'did:key:[A-Za-z0-9]{1,128}', refs['issuer'])
            or not all(DIGEST.fullmatch(refs[key]) for key in REFS)):
        raise ValueError('invalid BWF references')
    # A parser can collapse duplicate keys or alternative escape spellings.
    if json.dumps(record, ensure_ascii=False, separators=(',', ':')).encode() != raw:
        raise ValueError('noncanonical BWF encoding')
    return record
