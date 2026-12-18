"""Operator inputs are read locally, never baked into public artifacts."""

import os
import re


def domain():
    value = os.environ.get('ENGICLOUD_DOMAIN', '').lower()
    label = r'[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?'
    if len(value) > 253 or not re.fullmatch(rf'{label}(?:\.{label})+', value):
        raise SystemExit('Set ENGICLOUD_DOMAIN to the public DNS name without scheme, port or path')
    return value


def name(key):
    value = os.environ.get(key, '')
    if not re.fullmatch(r'[a-zA-Z0-9][a-zA-Z0-9_.-]{0,127}', value):
        raise SystemExit(f'Set {key} to a valid name')
    return value
