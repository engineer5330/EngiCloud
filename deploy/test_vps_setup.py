"""Exercise the bundled Ubuntu operations without touching the local machine."""
import importlib.util
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

SOURCE = Path(__file__).resolve().parents[1] / 'core/src/setup/remote.py'
SPEC = importlib.util.spec_from_file_location('vps', SOURCE)
vps = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(vps)

TCP = {'port': 443, 'protocol': 'tcp', 'source': 'any'}
UDP = {'port': 51820, 'protocol': 'udp', 'source': '192.0.2.0/24'}
V6 = {'port': 443, 'protocol': 'tcp', 'source': '2001:db8::1'}


def chain(name, words):
    return '\n'.join([f'-N {name}', *(f'-A {name} {word} -j ACCEPT' for word in words)])


class RemotePolicyTest(unittest.TestCase):
    def test_unknown_ufw_state_never_counts_as_disabled(self):
        with (patch.object(vps.shutil, 'which', return_value='/usr/sbin/ufw') as which,
              patch.object(vps, 'run') as cmd):
            cmd.return_value = 'Status: active\n\nTo  Action  From'
            self.assertTrue(vps.ufw_enabled())
            cmd.return_value = 'Status: inactive'
            self.assertFalse(vps.ufw_enabled())
            cmd.return_value = ''
            with self.assertRaisesRegex(vps.Failure, 'firewall'):
                vps.ufw_enabled()
            cmd.assert_called_with('ufw', 'status', error='firewall')
            which.return_value = None
            self.assertFalse(vps.ufw_enabled())

    def test_managed_ufw_changes_only_the_rules_that_differ(self):
        with (patch.object(vps, 'policy', return_value=dict(ssh=22, rules=[TCP, UDP])),
              patch.object(vps, 'ssh_port', return_value=22),
              patch.object(vps, 'firewall_conflict', return_value=False),
              patch.object(vps, 'docker_info', return_value=('', '', [], False)),
              patch.object(vps, 'ufw_enabled', return_value=True),
              patch.object(vps, 'live_rules_match', return_value=True) as verify,
              patch.object(vps, 'write'), patch.object(vps, 'digest', return_value=''),
              patch.object(vps, 'run') as run, patch.object(vps, 'ufw_rule') as rule):
            vps.firewall(dict(port=22, rules=[TCP, UDP]))
            run.assert_not_called()
            rule.assert_not_called()
            verify.assert_called_once_with(22, [TCP, UDP])
            vps.firewall(dict(port=22, rules=[TCP]))
            rule.assert_called_once_with(UDP, delete=True)
            run.assert_not_called()
            verify.assert_called_with(22, [TCP])

    def test_package_manager_runs_in_a_separate_unit_and_blocks_concurrent_setup(self):
        with patch.object(vps, 'run') as cmd:
            vps.apt("install", "ufw")
            args = cmd.call_args.args
            self.assertEqual(args[0], "systemd-run")
            self.assertIn("--wait", args)
            self.assertIn("--unit=" + vps.PACKAGE_UNIT, args)
            self.assertIn("--no-remove", args)
            self.assertNotIn("--pipe", args)
            self.assertEqual(args[-2:], ("install", "ufw"))
        with (patch.object(vps, 'platform_info', return_value=("24.04", "arm64")),
              patch.object(vps, 'active', return_value=True)):
            with self.assertRaisesRegex(vps.Failure, "busy"):
                vps.inspect()

    def test_ssh_hardening_checks_effective_policy_and_conditional_overrides(self):
        with TemporaryDirectory() as tmp:
            main = Path(tmp) / 'sshd_config'
            folder = Path(tmp) / 'sshd_config.d'
            folder.mkdir()
            managed = folder / '00-engicloud.conf'
            main.write_text(f'Include {folder}/*.conf\n#Match User guest\n')
            with (patch.object(vps, 'SSH_MAIN', main),
                  patch.object(vps, 'SSH_CONFIG', managed),
                  patch.object(vps, 'ssh_port', return_value=22) as port,
                  patch.object(vps, 'active', return_value=True),
                  patch.object(vps, 'run') as cmd):
                cmd.return_value = 'port 22\npasswordauthentication no\nkbdinteractiveauthentication yes\npermitrootlogin prohibit-password'
                self.assertEqual(vps.ssh_status(), (False, False, False))
                cmd.return_value = 'port 22\npasswordauthentication no\nkbdinteractiveauthentication no\npermitrootlogin no'
                port.return_value = 2202
                self.assertEqual(vps.ssh_status(), (True, False, False))
                port.return_value = 22
                vps.harden({'password': True, 'root': True})
                self.assertEqual(vps.ssh_status(), (False, True, True))
                original = managed.read_text()
                (folder / 'custom.conf').write_text('Match User guest\n  PasswordAuthentication yes\n')
                with self.assertRaisesRegex(vps.Failure, 'sshConflict'):
                    vps.harden({'password': True, 'root': True})
                self.assertEqual(managed.read_text(), original)
                (folder / 'custom.conf').write_text('Include extra.conf')
                self.assertTrue(vps.ssh_status()[0])
                (folder / 'custom.conf').write_text('')
                managed.write_text('AllowUsers example\n')
                self.assertTrue(vps.ssh_status()[0])

    def test_kernel_rules_not_just_saved_ufw_configuration(self):
        ssh = '-p tcp -m tcp --dport 2222'
        https = '-p tcp -m tcp --dport 443'
        udp = '-s 192.0.2.0/24 -p udp -m udp --dport 51820'
        target = [TCP, UDP]
        with patch.object(vps, 'run') as cmd:
            for ipv4, ipv6, expected in [
                ([ssh, https, udp], [ssh, https], True),
                ([ssh], [ssh, https], False),
                ([ssh, https, udp], [ssh], False),
                ([ssh, https, udp, https], [ssh, https], False),
                ([ssh, https, udp.replace('192.0.2.0', '198.51.100.0')], [ssh, https], False),
            ]:
                cmd.side_effect = ['-P INPUT DROP', chain('ufw-user-input', ipv4),
                                   '-P INPUT DROP', chain('ufw6-user-input', ipv6)]
                self.assertIs(vps.live_rules_match(2222, target), expected)
            cmd.side_effect = ['-P INPUT ACCEPT', chain('ufw-user-input', [ssh])]
            self.assertFalse(vps.live_rules_match(2222, []))
            cmd.side_effect = ['-P INPUT DROP', chain('ufw-user-input', [ssh]), '-P INPUT DROP',
                               chain('ufw6-user-input', [ssh, '-s 2001:db8::1/128 ' + https])]
            self.assertTrue(vps.live_rules_match(2222, [V6]))

    def test_docker_uses_pre_translation_external_port_and_source(self):
        four = vps.docker_rules([UDP, V6], 4)
        six = vps.docker_rules([UDP, V6], 6)
        self.assertIn(['-s', UDP['source'], '-p', 'udp', '-m', 'conntrack', '--ctstate',
                       'DNAT', '--ctorigdstport', '51820', '-j', 'RETURN'], four)
        self.assertNotIn(UDP['source'], str(six))
        self.assertNotIn(V6['source'], str(four))
        self.assertIn(V6['source'], str(six))
        for entries in (four, six):
            self.assertEqual(entries[-2:], [['-o', 'docker+', '-j', 'DROP'], ['-o', 'br-+', '-j', 'DROP']])
            self.assertIn('ESTABLISHED,RELATED', entries[2])

    def test_ssh_and_docker_api_are_not_extra_public_services(self):
        for port in (0, 2202, 2375, 2376, 65536):
            with self.assertRaises(vps.Failure):
                vps.valid_rules([{**TCP, 'port': port}], 2202)
        vps.valid_rules([{**UDP, 'port': 2202}], 2202)

    def test_listeners_omit_addresses_and_duplicate_sockets(self):
        with patch.object(vps, 'run', return_value=(
            'udp UNCONN 0 0 192.0.2.7%eth0:68 0.0.0.0:*\n'
            'udp UNCONN 0 0 127.0.0.53%lo:53 0.0.0.0:*\n'
            'tcp LISTEN 0 100 0.0.0.0:22 0.0.0.0:*\n'
            'tcp LISTEN 0 100 [::]:22 [::]:*\n'
            'tcp LISTEN 0 100 [::1]:9000 [::]:*\n'
            'udp UNCONN 0 0 *:51820 *:*')):
            self.assertEqual(vps.socket_snapshot(), [{'port': 22, 'protocol': 'tcp'},
                                                    {'port': 51820, 'protocol': 'udp'}])

    def test_udp_recheck_keeps_new_and_persistent_services(self):
        ssh = {'port': 22, 'protocol': 'tcp'}
        short = {'port': 59583, 'protocol': 'udp'}
        vpn = {'port': 51820, 'protocol': 'udp'}
        web = {'port': 443, 'protocol': 'tcp'}
        with (patch.object(vps, 'socket_snapshot', side_effect=[
                [ssh], [ssh, vpn, short], [ssh, web, vpn]]),
              patch.object(vps.time, 'sleep') as wait):
            self.assertEqual(vps.listeners(), [ssh])
            wait.assert_not_called()
            self.assertEqual(vps.listeners(), [ssh, web, vpn])
            wait.assert_called_once()

    def test_automatic_rollback_reloads_a_previously_enabled_ufw(self):
        state = dict(active=True, firewall=True, hardening=False, files=[])
        with (patch.object(vps, 'guard_state', return_value=state),
              patch.object(vps, 'run') as run,
              patch.object(vps, 'ufw_enabled', return_value=True),
              patch.object(vps, 'policy', return_value={'ssh': 22, 'rules': []}),
              patch.object(vps, 'live_rules_match', return_value=False),
              patch.object(vps, 'disarm') as disarm):
            with self.assertRaises(vps.Failure):
                vps.restore()
            run.assert_any_call('ufw', 'reload', seconds=None, error='firewall')
            self.assertFalse(any('enable' in call.args for call in run.call_args_list))
            disarm.assert_not_called()

    def test_rollback_verifies_the_kernel_before_removing_the_snapshot(self):
        state = dict(active=True, firewall=True, hardening=False, files=[])
        with (
            TemporaryDirectory() as tmp,
            patch.object(vps, 'guard_state', return_value=state) as guard,
            patch.object(vps, 'run') as run,
            patch.object(vps, 'ufw_enabled', return_value=True),
            patch.object(vps, 'policy', return_value={'ssh': 2202, 'rules': [TCP]}),
            patch.object(vps, 'live_rules_match', side_effect=[False, True]) as live,
            patch.object(vps, 'HOOK', Path(tmp) / 'docker.py'),
            patch.object(vps, 'clear_chains') as clear,
            patch.object(vps, 'disarm') as disarm,
        ):
            vps.restore()
            guard.assert_called_once_with(None)
            run.assert_any_call('ufw', 'reload', seconds=None, error='firewall')
            self.assertEqual(live.call_count, 2)
            live.assert_called_with(2202, [TCP])
            clear.assert_called_once()
            disarm.assert_called_once()

    def test_custom_automatic_update_sources_stop_the_operation(self):
        with (patch.object(vps, 'run', return_value='Unattended-Upgrade::Allowed-Origins:: "custom:repo";'),
              patch.object(vps, 'installed', return_value=True),
              patch.object(vps, 'UPDATES'),
              patch.object(vps, 'refresh') as refresh):
            with self.assertRaisesRegex(vps.Failure, 'updateConflict'):
                vps.updates()
            refresh.assert_not_called()
