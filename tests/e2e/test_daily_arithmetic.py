"""Model errors are scores; missing or altered evidence must block qualification."""
from concurrent.futures import ThreadPoolExecutor
from types import SimpleNamespace
import threading
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import runpy
import unittest


daily = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'scripts/rust-daily.py'))
score = daily['arithmetic_evidence']


def stream(text, reason='stop'):
    choices = [{'delta': {'content': part}} for part in text] + [{'delta': {}, 'finish_reason': reason}]
    return b''.join(b'data: ' + json.dumps({'choices': [part]}).encode() + b'\n\n'
                    for part in choices) + b'data: [DONE]\n\n'


def reply(text):
    return dict(role='assistant', content=[dict(type='text', text=text)], stopReason='stop')


class DailyArithmetic(unittest.TestCase):
    def test_held_stream_is_not_evidence_of_a_durable_user_turn(self):
        from rust_tabs import second_prompt

        def journal(*entries):
            return ''.join(json.dumps(entry) + '\n' for entry in entries)

        first = journal(dict(message=reply('end-first-a')))
        user = dict(message=dict(role='user', content=[dict(type='text', text='second-a')]))
        partial = dict(message=dict(reply('begin-second-a'), stopReason='error'))
        for extra in ('', journal(dict(type='title', title='second-a')), journal(partial)):
            self.assertFalse(second_prompt(first + extra, 'a', allow_missing=True))
            with self.assertRaises(RuntimeError):
                second_prompt(first + extra, 'a', allow_missing=False)
        for extra in (journal(user), journal(user, partial)):
            self.assertTrue(second_prompt(first + extra, 'a', allow_missing=False))
        with self.assertRaises(RuntimeError):
            second_prompt(first + journal(user, user), 'a', allow_missing=True)

    def test_stale_frame_cannot_prove_idle_tab_labels(self):
        from rust_tab_model import check_frame
        pending = ['amber / Draft     birch / Draft     cobalt / Draft', ' fixtures │ 21 times 2?', ' 42 │ working']
        check_frame(pending, '21 times 2?')
        with self.assertRaises(RuntimeError):
            check_frame(pending, '21 times 2?', '42')
        check_frame(pending + [' │ 42'], '21 times 2?', '42')
        renamed = ['My notes     birch / Draft     Review later', ' │ 21 times 2?', ' │ 42']
        with self.assertRaises(RuntimeError):
            check_frame(renamed, '23 times 2?', '46')
        with self.assertRaises(RuntimeError):
            check_frame([renamed[0], ' │ 23 times 2?', ' │ working'], '23 times 2?', '46')

    def test_direct_response_needs_a_completed_generation(self):
        split = b'data: {"choices":[{"delta":{"content":"4"}},{"delta":{"content":"2"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n'
        for invalid in [split, stream('42', 'length'), stream('42', None), stream(''), stream('  ')]:
            with self.assertRaises(RuntimeError):
                daily['streamed_text'](invalid.splitlines())

    def test_direct_baseline_reports_conflicting_numbers_separately(self):
        from rust_tab_model import classify
        self.assertEqual(classify('42\n', '42'), 'exact')
        self.assertEqual(classify('Answer: 42.', '42'), 'expected number with extra text')
        self.assertEqual(classify('84\n21 times 2 is 42.', '42'), 'multiple numbers including expected')
        for wrong in ['142', '-42', '42.5', 'nothing']:
            self.assertEqual(classify(wrong, '42'), 'missing or incorrect number')

    def test_answer_rows_do_not_match_question_digits_or_status_counters(self):
        from rust_tab_model import check_answer
        check_answer('question 42\n 42 \n  \n result ', 'question 42', '42\n\nresult')
        for tail in ['142', '42 tokens', 'status 42', '', '4\n2']:
            with self.assertRaises(RuntimeError):
                check_answer('question 42\n' + tail, 'question 42', '42')

    def test_expired_inference_waiter_cancels_entire_cohort(self):
        from rust_tab_model import Admission
        gate = Admission()
        lab = SimpleNamespace(admit=lambda: {}, stopping=threading.Event(), guard_error=None)
        self.assertFalse(gate.wait(lab, timeout=0))
        with self.assertRaises(RuntimeError):
            gate.approve(lab)
        self.assertFalse(gate.wait(lab))

    def test_rejected_admission_never_releases_waiting_generations(self):
        from rust_tab_model import Admission
        def refuse():
            raise RuntimeError('pressure')
        lab = SimpleNamespace(admit=refuse, stopping=threading.Event(), guard_error=None)
        gate = Admission()
        ready = threading.Barrier(4)
        def request():
            ready.wait(3)
            return gate.wait(lab)
        with ThreadPoolExecutor(max_workers=3) as workers:
            pending = [workers.submit(request) for _ in range(3)]
            try:
                ready.wait(3)
                with self.assertRaisesRegex(RuntimeError, 'pressure'):
                    gate.approve(lab)
            finally:
                gate.cancel()
            self.assertEqual([p.result(timeout=3) for p in pending], [False] * 3)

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
