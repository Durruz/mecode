"""Discover tools lazily; reuse the same stdio connection within a turn."""
import json
from contextlib import ExitStack
from freehand.mcp import Client, result_text


class McpTools(ExitStack):
    def __init__(self, config, cwd):
        super().__init__()
        config = config or {}
        self.servers = {name: dict(server, cwd=str(cwd)) for name, server in config.get('servers', {}).items()}
        self.connections = {}
        self.specs = config.get('specs', [])

    def run(self, name, args):
        server = args.get('server')
        if not isinstance(server, str) or server not in self.servers:
            return 'Unknown or disabled MCP server.'
        try:
            if server not in self.connections:
                client = self.enter_context(Client(server, self.servers[server], timeout=90))
                tools = {t['name']: {k: t[k] for k in ('name', 'description', 'inputSchema') if k in t}
                         for t in client.tools() if isinstance(t.get('name'), str)}
                self.connections[server] = client, tools
            client, tools = self.connections[server]
            if name == 'mcp_list':
                output = json.dumps(list(tools.values()), ensure_ascii=False)
            else:
                tool = args.get('tool')
                if tool not in tools:
                    return 'Unknown tool. Request mcp_list first.'
                values = json.loads(args.get('arguments_json', '{}'))
                if not isinstance(values, dict):
                    return 'Provide arguments_json as a JSON object.'
                result = client.call(tool, values)
                output = ('MCP error: ' if result.get('isError') else '') + result_text(result)
            return output[:32000] + ('\n[truncated]' if len(output) > 32000 else '')
        except (json.JSONDecodeError, TypeError):
            return 'Invalid arguments or invalid JSON returned by MCP.'
        except Exception as exc:
            # Never include the launch command, stderr or environment in the transcript.
            self.connections.pop(server, None)
            return f'MCP server unavailable ({type(exc).__name__}). Check setup and try again.'
