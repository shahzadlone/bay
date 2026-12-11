// Guest-only Pi v1.9 session lifecycle extension. No host path or socket.
import { writeFileSync, renameSync } from 'node:fs';
export default function register(pi) {
  pi.on('session_start', (_event, ctx) => {
    const id = ctx.sessionManager.getSessionId();
    const target = '/home/dev/.bay/pi-active';
    const temp = `${target}.${process.pid}`;
    writeFileSync(temp, id + '\n', { mode: 0o600 });
    renameSync(temp, target);
  });
}
