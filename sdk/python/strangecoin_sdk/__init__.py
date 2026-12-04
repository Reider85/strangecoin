"""Pure-Python agent SDK for Strangecoin (AI-P05).

No Rust toolchain, no wheel with native code: everything speaks JSON-RPC over
HTTP using the standard library. LangChain / AutoGen / CrewAI wrappers import
their framework lazily and fail with a typed error when it is absent.
"""
