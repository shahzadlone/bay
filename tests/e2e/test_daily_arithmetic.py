"""Model errors are scores; missing or altered evidence must block qualification."""
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import runpy
import unittest


score = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'scripts/rust-daily.py'))['arithmetic_evidence']


def stream(text):
    return b''.join(b'data: ' + json.dumps({'choices': [{'delta': {'content': part}}]}).encode() + b'\n\n'
                    for part in text) + b'data: [DONE]\n\n'


def reply(text):
    return dict(role='assistant', content=[dict(type='text', text=text)], stopReason='stop')


class DailyArithmetic(unittest.TestCase):
    def test_intact_wrong_digits_are_not_a_transport_failure(self):
        for actual, expected in [('142', '42'), ('42', '42'), ('33', '33'), ('033', '33')]:
            with self.subTest(actual=actual), redirect_stdout(io.StringIO()) as output:
                score([stream(actual)], [reply(actual)], actual + '\n', 1, expected)
                verdict = json.loads(output.getvalue())
                self.assertEqual(verdict['actual'], actual)
                self.assertEqual(verdict['model_correct'], actual == expected)

    def test_invalid_turns_emit_no_score(self):
        good = stream('42')
        for streams, messages, stdout, count in [
            ([], [reply('42')], '42', 1),
            ([good, good], [reply('42')], '42', 1),
            ([good], [reply('42')], '42', 2),
            ([good.split(b'[DONE]')[0]], [reply('42')], '42', 1),
            ([good], [reply('42'), reply('42')], '42', 1),
            ([good], [dict(reply('42'), stopReason='length')], '42', 1),
            ([good], [reply('142')], '142', 1),
            ([good], [reply('42')], '142', 1),
            *[([stream(s)], [reply(s)], s, 1) for s in ('', '٤٢', 'answer: 42')],
        ]:
            with self.subTest(stdout=stdout), redirect_stdout(io.StringIO()) as output:
                with self.assertRaises(RuntimeError):
                    score(streams, messages, stdout, count, '42')
                self.assertEqual(output.getvalue(), '')


if __name__ == '__main__':
    unittest.main()
