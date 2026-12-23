import importlib.util
from pathlib import Path
import unittest
from unittest.mock import Mock, patch
import io
import signal

spec = importlib.util.spec_from_file_location('idle', Path(__file__).with_name('idle-shutdown.py'))
idle = importlib.util.module_from_spec(spec)
spec.loader.exec_module(idle)


class IdleTests(unittest.TestCase):
    def test_continuous_empty(self):
        self.assertEqual(idle.empty_since(0, 0, 100), 100)
        self.assertEqual(idle.empty_since(100, 0, 999), 100)
        self.assertIsNone(idle.empty_since(100, 1, 999))
        self.assertIsNone(idle.empty_since(100, None, 999))
        self.assertIsNone(idle.empty_since(1000, 0, 999))
        self.assertIsNone(idle.empty_since(float('nan'), 0, 999))

    def test_fifteen_minute_boundary(self):
        self.assertFalse(idle.shutdown_due(100, 999))
        self.assertTrue(idle.shutdown_due(100, 1000))

    def test_status_failure_reopens_admission(self):
        calls = []
        def unavailable():
            raise OSError('test connection failure')
        with self.assertRaises(OSError):
            idle.shutdown(unavailable, lambda *args: calls.append(args))
        self.assertEqual(calls[-1], ('start', *reversed(idle.PROXIES)))
        self.assertNotIn(('poweroff',), calls)

    def test_engine_stop_waits_without_kill(self):
        engine_spec = importlib.util.spec_from_file_location('engine', Path(__file__).with_name('run-engine.py'))
        engine = importlib.util.module_from_spec(engine_spec)
        engine_spec.loader.exec_module(engine)
        child = Mock()
        child.stdin = io.StringIO()
        child.poll.side_effect = [None, None, None, 0]
        child.returncode = 0
        handlers = {}
        def register(signum, handler):
            handlers[signum] = handler
        with patch.object(engine.signal, 'signal', side_effect=register), \
             patch.object(engine.subprocess, 'Popen', return_value=child), \
             patch.object(engine.time, 'sleep', side_effect=lambda _: handlers[signal.SIGTERM](None, None)):
            self.assertEqual(engine.main(), 0)
        self.assertEqual(child.stdin.getvalue(), 'stop\n')
        child.kill.assert_not_called()
        child.terminate.assert_not_called()

    def run_shutdown(self, count, result='success', code='0'):
        calls = []
        def run(*args):
            calls.append(args)
            return result if '--property=Result' in args else code
        outcome = idle.shutdown(lambda: count, run)
        return outcome, calls

    def test_save_before_poweroff(self):
        outcome, calls = self.run_shutdown(0)
        self.assertTrue(outcome)
        self.assertEqual(calls[0], ('stop', *idle.PROXIES))
        self.assertEqual(calls[1], ('stop', 'horizon.service'))
        self.assertEqual(calls[-1], ('poweroff',))

    def test_late_player_cancels(self):
        outcome, calls = self.run_shutdown(1)
        self.assertFalse(outcome)
        self.assertEqual(calls[-1], ('start', *reversed(idle.PROXIES)))
        self.assertNotIn(('stop', 'horizon.service'), calls)

    def test_failure_never_powers_off(self):
        for result, code in [('failed', '0'), ('success', '1')]:
            calls = []
            def run(*args):
                calls.append(args)
                return result if '--property=Result' in args else code
            with self.assertRaises(RuntimeError):
                idle.shutdown(lambda: 0, run)
            self.assertNotIn(('poweroff',), calls)


if __name__ == '__main__':
    unittest.main()
