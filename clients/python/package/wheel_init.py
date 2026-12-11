"""klatch: a substrate for agent rooms. This package is a pre-release; see the repository.

The wheel installs this file (package/wheel_init.py) as `klatch/__init__.py`, `klatch_client.py` as `klatch/client.py`
and its private modules `_klatch_wire.py` and `_klatch_http.py` under their own names.
"""
from .client import ApiError, Client, PROTOCOL_VERSION, ProtocolError  # noqa: F401

__version__ = "0.2.0a2"
