"""Mihomo rule sets distributed with the image and the panel update."""
from base64 import b64decode
from hashlib import sha256


TELEGRAM_IP = b64decode(
    "KLUv/UQAPgDNAwBEBE1SUwEBAA4AAAkAAP//W2nAwf9sBAAX/zgAO/+VmqAAr/+5TJcA/"
    "yABBnwE6P8gAQso8jwAPT8/KgrygAAAKgrygP//GiBAg5F5YJfgpu3QeSxbGPG41ouhXCP8A"
    "IHZEQ6XSQ6TsYzLwwcHOYzEIpc+Qc1gDAwOnsts7w=="
)


def telegram_ip_source(payload=TELEGRAM_IP):
    source_id = sha256(b"uvpnc-builtin-telegram-ip").hexdigest()[:32]
    digest = sha256(payload).hexdigest()
    return source_id, {
        "name": "telegram-ip", "kind": "mrs", "behavior": "ipcidr", "url": "",
        "file": f"{source_id}-{digest}.mrs", "size": len(payload), "sha256": digest,
    }
