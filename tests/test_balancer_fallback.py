import re
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

source = Path(__file__).resolve().parents[1] / "vendor" / "panel" / "panel"
sys.path.insert(0, str(source))

import vpn_balancers as balancers


def row(name, failure, *members):
    return {"name": name, "strategy": "round-robin", "failure": failure, "members": list(members)}


class BalancerFallbackTests(unittest.TestCase):
    def test_primary_pools_run_in_chain_order_and_keep_terminal_block(self):
        db = {
            "balancers": {
                "A": row("First", "B", "node:one"),
                "B": row("Second", "C"),
                "C": row("Last", "REJECT", "node:two"),
            },
            "nodes": [{"proxy": {"name": name}} for name in ("one", "two")],
        }
        config = {group["name"]: group for group in balancers.policy_groups(db, {"one": "CH1", "two": "CH2"})}
        self.assertEqual(config["A"]["proxies"], ["REJECT", "A-POOL", "C-POOL"])
        self.assertEqual(config["B"]["proxies"], ["REJECT", "C-POOL"])
        self.assertEqual(config["C-POOL"]["strategy"], "round-robin")
        self.assertEqual(config["C-POOL"]["proxies"], ["CH2"])

    def test_terminal_actions_work_with_empty_pools(self):
        for action in ("DIRECT", "REJECT", "LOADBALANCE"):
            with self.subTest(action=action):
                db = {"balancers": {"A": row("First", "B"), "B": row("Second", action)}}
                config = {group["name"]: group for group in balancers.policy_groups(db, {})}
                self.assertEqual(config["A"], {"name": "A", "type": "select", "proxies": [action]})

    def test_direct_is_tried_after_all_nonempty_pools(self):
        db = {
            "balancers": {"A": row("First", "B", "node:one"), "B": row("Second", "DIRECT", "node:two")},
            "nodes": [{"proxy": {"name": name}} for name in ("one", "two")],
        }
        config = {group["name"]: group for group in balancers.policy_groups(db, {"one": "CH1", "two": "CH2"})}
        self.assertEqual(config["A"]["proxies"], ["A-POOL", "B-POOL", "DIRECT"])
        self.assertEqual(config["B"]["proxies"], ["B-POOL", "DIRECT"])

    def test_form_excludes_self_and_transitive_cycle(self):
        db = {"balancers": {
            "A": row("First", "B"), "B": row("Second", "C"), "C": row("Third", "DIRECT"),
            "D": row("Independent", "REJECT"),
        }}
        with patch.object(balancers.manager, "read", return_value=db):
            page = balancers.render()
        editor = page.split('id="balancer-C"', 1)[1].split("</dialog>", 1)[0]
        options = editor.split('<select name="failure">', 1)[1].split("</select>", 1)[0]
        self.assertEqual(re.findall(r'<option value="([^"]+)"', options), ["REJECT", "DIRECT", "LOADBALANCE", "D"])

    def test_save_revalidates_current_graph_and_rejects_missing_targets(self):
        db = {"balancers": {"A": row("First", "B"), "B": row("Second", "C"), "C": row("Third", "DIRECT")}}
        data = {"balancer": ["C"], "name": ["Third"], "strategy": ["fallback"]}
        with patch.object(balancers.manager, "read", return_value=db), patch.object(balancers.manager, "put") as put:
            for target, message in (("C", "Цикл"), ("A", "Цикл"), ("missing", "не найден")):
                with self.subTest(target=target), self.assertRaisesRegex(ValueError, message):
                    balancers.change({**data, "failure": [target]})
            put.assert_not_called()
        self.assertEqual(db["balancers"]["C"]["failure"], "DIRECT")

    def test_valid_existing_backup_is_saved(self):
        db = {"balancers": {"A": row("First", "REJECT"), "B": row("Second", "DIRECT")}}
        data = {"balancer": ["A"], "name": ["First"], "strategy": ["fallback"], "failure": ["B"]}
        with patch.object(balancers.manager, "read", return_value=db), \
             patch.object(balancers.manager, "put") as put, patch.object(balancers.manager, "sync") as sync:
            balancers.change(data)
        put.assert_called_once_with(balancers.manager.DB, db)
        sync.assert_called_once_with()
        self.assertEqual(db["balancers"]["A"]["failure"], "B")

    def test_delete_is_refused_when_another_group_uses_the_backup(self):
        db = {"balancers": {"A": row("First", "B"), "B": row("Second", "REJECT")}}
        with patch.object(balancers.manager, "read", return_value=db), patch.object(balancers.manager, "put") as put:
            with self.assertRaisesRegex(ValueError, "резервный"):
                balancers.change({"balancer": ["B"], "operation": ["delete"]})
            put.assert_not_called()
