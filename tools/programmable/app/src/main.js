// A source run yields one request. The host, not this module, grants the effect.
const workspace = grant => ({
  read: path => ({ grant, op: 'read', path }),
  write: (path, value) => ({ grant, op: 'write', path, value }),
  checkpoint: () => ({ grant, op: 'checkpoint' }),
});

module.exports = input => {
  const ws = workspace(input.grant);
  switch (input.step) {
    case 'start': return ws.read('input.json');
    case 'read': return ws.write('result.json', { n: 2 * input.value.n });
    case 'written': return ws.checkpoint();
    case 'saved': return { point: input.point };
    default: throw new Error('unknown workspace step');
  }
};
