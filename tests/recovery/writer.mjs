// Loaded by the real OMP runtime, offline, in a disposable Process Draft.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

export default function () {
  if (process.cwd() !== '/work/repo' || process.env.HOME !== '/home/dev' || existsSync('/scratch/state')) {
    throw new Error('wrong guest sandbox');
  }
  const files = ['active', '/home/dev/active'];
  const values = files.map(path => readFileSync(path, 'utf8')).join('');
  if (values === 'BB') {
    writeFileSync('/home/dev/reopened', 'verified', { flag: 'wx' });
    return;
  }
  if (values !== 'AA') throw new Error('inconsistent guest state');
  for (const path of files) writeFileSync(path, 'B', { flag: 'r+' });
  // Remain in this extension until the host freezes and stops the run.
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 60000);
  throw new Error('guest Stop deadline missed');
}
