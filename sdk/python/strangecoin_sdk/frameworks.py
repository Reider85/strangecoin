"""Minimal framework tool wrappers (honest scope, AI-P05 task 7).

Each wrapper imports its framework lazily: using the SDK without LangChain,
AutoGen or CrewAI installed never crashes at import time. The returned tool
objects are plain callables, not deep framework integrations.
"""

from typing import Any, Callable, Dict

from .rpc import SdkError


def langchain_tools(rpc: Any) -> Dict[str, Callable[..., Any]]:
    """Return LangChain-compatible tool functions; lazy import fails honestly."""
    try:
        import langchain_core  # noqa: F401
    except ImportError as error:
        raise SdkError("FrameworkNotInstalled", f"langchain-core: {error}") from error
    return {
        "get_balance": lambda address: rpc.get_balance(address),
        "get_block": lambda tag: rpc.call("eth_getBlockByNumber", [tag, False]),
        "get_nonce": lambda address: rpc.get_transaction_count(address),
    }


def autogen_tools(rpc: Any) -> Dict[str, Callable[..., Any]]:
    try:
        import autogen_agentchat  # noqa: F401
    except ImportError as error:
        raise SdkError("FrameworkNotInstalled", f"autogen-agentchat: {error}") from error
    return {"submit_transaction": lambda raw: rpc.send_raw_transaction(raw)}


def crewai_tools(rpc: Any) -> Dict[str, Callable[..., Any]]:
    try:
        import crewai  # noqa: F401
    except ImportError as error:
        raise SdkError("FrameworkNotInstalled", f"crewai: {error}") from error
    return {"get_activity": lambda session, address: rpc.get_activity(session, address)}
