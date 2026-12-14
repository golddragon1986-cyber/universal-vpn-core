"""Compare Rust leastLoad with the release implementation on synthetic windows."""
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / 'vendor/panel/panel'))
from vpn_profile_policy import rank_outbounds

EXE = HERE / 'rust/target/debug' / ('uvpnc-lab.exe' if os.name == 'nt' else 'uvpnc-lab')


@unittest.skipUnless(EXE.is_file(), 'Run cargo build for the host first')
class Parity(unittest.TestCase):
    @patch.dict(os.environ, UVPNC_RUST_PANEL='0')
    def test_completed_windows(self):
        randomizer = random.Random(20261213)
        pick = randomizer.choice
        tags = ['t', 't-2', 't-3', 'Швеция', 'резерв']
        for n in range(160):
            p = dict(candidate_tags=tags, observe_tags=tags[:pick([2,4,5])],
                     probe=dict(mode=pick(['burst', 'regular']), sampling=pick([1,3,7]),
                                interval_seconds=pick([1,10,120])),
                     expected=pick([0,1,2,6]), max_rtt_ms=pick([0,100,1000]),
                     tolerance=pick([0,.33,.34,1]), fallback_tag=pick(['','резерв']),
                     cost_by_tag={'t-2':pick([.4,1,1.5,2])}, baselines_ms=pick([[],[150],[20,60,150]]))
            obs = {tag: [(t,pick([None,None,5.25,66,100,200,1250])) for t in range(1,pick([2,8,11,12]))]
                   for tag in tags}
            expected = list(rank_outbounds(p, obs, now=10))
            request = json.dumps(dict(policy=p, observations=obs, now=10)).encode()
            actual = json.loads(subprocess.check_output([EXE, 'rank'], input=request,timeout=5))
            self.assertEqual(expected, actual, msg=f"window {n}")


if __name__ == '__main__':
    unittest.main()
