"""First-class Model Context Protocol (MCP) server for TalosCI (PLAN.md §2.6)."""

from talos_ci.mcp_server.server import (
    DEFAULT_PROTECTED_BRANCHES,
    TalosMcpService,
    create_mcp_server,
)

__all__ = [
    "DEFAULT_PROTECTED_BRANCHES",
    "TalosMcpService",
    "create_mcp_server",
]
