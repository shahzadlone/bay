"""Fleet admission regressions. No Bay processes, guests or retained runs."""
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from lab import Lab
from resume_fleet import CWD, DEFRA, DEFRA_BUNDLE, accept_store, gentle_gate, prior_inputs


class Continuation(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        self.src = root / 'e12345678'
        self.lab = SimpleNamespace(root=root / 'enewtrial', bin='bay', stores={}, note=Mock())
        for d in ('', 's', 's/images', 's/projects', 'proof', 'curated', 'seed', 'folders'):
            (self.src / d).mkdir(mode=0o700)
        self.owner = 'a' * 32
        self.image = 'b' * 64
        self.profile = 'c' * 64
        self.rev = 'd' * 40
        for name, content in [('s/owner', self.owner), ('fixture.bundle', ''),
                              (f's/images/{self.image}.tar', '')]:
            self.file(name, content)
        self.ids = [f'p000001-{i:02d}' for i in range(50)]
        self.census = {'vm-' + p: 'stopped' for p in self.ids}
        self.opening = [dict(event='verified-baseline', head=DEFRA, public_bundle_sha256=DEFRA_BUNDLE),
                        dict(event='input-locks', image=self.image, revision=self.rev),
                        dict(event='published', version=1, digest=self.profile)]
        for p in self.ids:
            self.opening.extend(self.command(a) for a in (['bay', 'enroll', p],
                ['bay', 'exec', p, '--', 'git', 'rev-parse', 'HEAD^'], ['bay', 'stop', p]))
        self.failure = dict(event='failure', scenario='fleet', error='host reserve/pressure gate: {}')
        self.closed = [dict(event='shutdown-census', registry='s', states=self.census),
                       dict(event='cleanup', errors=[]), dict(event='result', scenario='fleet', passed=False)]

    def file(self, name, text):
        path = self.src / name
        path.touch(mode=0o600)
        path.write_text(text)

    @staticmethod
    def command(argv):
        return dict(event='command', registry='s', argv=argv, rc=0)

    def receipt(self, *rows):
        self.file('proof/events.jsonl', '\n'.join(map(json.dumps, rows)))

    def test_interrupted_dispatch_is_excluded_and_claim_precedes_admission(self):
        # No pane-run receipt: the stop may have interrupted the launching CLI.
        workspace = self.command(['herdr', '--session', 'e', 'workspace', 'create', '--cwd', str(self.src),
                                  '--label', self.ids[0], '--no-focus'])
        self.receipt(*self.opening, workspace, self.failure, *self.closed)
        with self.assertRaisesRegex(RuntimeError, 'owner mismatch'):
            prior_inputs(self.lab, self.src, 'f' * 32)
        self.assertEqual(prior_inputs(self.lab, self.src, self.owner), self.profile)
        self.assertEqual(self.lab.reuse['active'], self.ids[1:26])
        # The first measured attempt might stop in begin_guard(), before accept_store().
        other = SimpleNamespace(root=self.lab.root.with_name('eanother1'))
        with self.assertRaisesRegex(RuntimeError, 'already claimed'):
            prior_inputs(other, self.src, self.owner)
        self.assertEqual((self.src / 'gentle-ramp.claim').read_text().strip(), str(self.lab.root))

    def test_cleanup_stop_does_not_finish_an_interrupted_initial_save(self):
        self.receipt(*self.opening[:-1], self.failure, self.opening[-1], *self.closed)
        with self.assertRaisesRegex(RuntimeError, 'initial save'):
            prior_inputs(self.lab, self.src, self.owner)
        self.assertFalse((self.src / 'gentle-ramp.claim').exists())

    def test_vm_alias_or_remembered_session_does_not_adopt_old_store(self):
        self.receipt(*self.opening, self.failure, *self.closed)
        prior_inputs(self.lab, self.src, self.owner)
        self.lab.image_hash = self.image
        projects = [dict(id=p, vm='vm-'+p, owner=self.owner, phase='stopped', image=self.image,
                         applied=self.profile, profile=self.profile, revision=self.rev,
                         binding=str(self.src/'folders'/p), network='balanced', entry_kind='omp',
                         cwd=CWD, memory_mib=768, cpus=1) for p in self.ids]
        def query(args):
            if args[-1]=='--json': out=json.dumps(projects)
            elif args[-1]=='doctor': out=json.dumps(dict(owner=self.owner,backend=self.census))
            else: out=self.owner
            return SimpleNamespace(stdout=out)
        self.lab.cmd = query
        projects[0]['vm'] = projects[1]['vm']
        with self.assertRaisesRegex(RuntimeError, 'VM census'):
            accept_store(self.lab, self.profile)
        self.assertNotIn('s', self.lab.stores)
        projects[0]['vm'] = 'vm-'+self.ids[0]
        projects[0]['conversations'] = {'pi': 'retained'}
        with self.assertRaisesRegex(RuntimeError, 'remembered conversations'):
            accept_store(self.lab, self.profile)
        self.assertNotIn('s', self.lab.stores)


class GentleGate(unittest.TestCase):
    def test_window_restarts_after_an_intervening_pressure_sample(self):
        def sample(psi): return dict(memory_full_avg10=psi, available_mib=6400)
        clock = SimpleNamespace(now=0)
        def sleep(seconds): clock.now += seconds
        def admit(): return sample(0.31 if clock.now == 6 else 0.30)
        with patch('resume_fleet.time', SimpleNamespace(monotonic=lambda: clock.now, sleep=sleep)):
            gentle_gate(SimpleNamespace(admit=admit))
        self.assertEqual(clock.now, 16)

    def test_delayed_observation_past_deadline_cannot_admit(self):
        for psi in (0, 0.5):
            ticks = iter((0, 0, 41))
            sample = dict(memory_full_avg10=psi, available_mib=7000)
            lab = object.__new__(Lab)
            lab.guard_failure = None
            lab.admit = lambda: sample
            with patch('resume_fleet.time', SimpleNamespace(monotonic=lambda: next(ticks), sleep=lambda _: None)):
                with self.assertRaisesRegex(RuntimeError, 'admission timeout'):
                    gentle_gate(lab)
            self.assertEqual(lab.guard_failure, ('foreground', sample))
            self.assertIn('eight-second window', lab.guard_reason)

    def test_hard_stop_ends_the_ramp_without_a_retry(self):
        hard_stop = Mock(side_effect=RuntimeError('host reserve/pressure gate'))
        with self.assertRaisesRegex(RuntimeError, 'host reserve/pressure gate'):
            gentle_gate(SimpleNamespace(admit=hard_stop))
        hard_stop.assert_called_once()
