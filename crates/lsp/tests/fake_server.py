import argparse
import json
import socket
import subprocess
import sys


def read_frame():
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        name, value = line.decode("ascii").split(":", 1)
        if name.lower() == "content-length":
            length = int(value.strip())
    if length is None:
        raise ValueError("missing Content-Length")
    return json.loads(sys.stdin.buffer.read(length))


def send(message):
    body = json.dumps(message, separators=(",", ":")).encode()
    sys.stdout.buffer.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    sys.stdout.buffer.flush()


def result(request, value):
    send({"jsonrpc": "2.0", "id": request["id"], "result": value})


def capabilities(mode):
    if mode == "limited":
        return {"definitionProvider": True, "textDocumentSync": 1}
    encoding = "utf-16" if mode == "utf16" else "utf-8"
    return {
        "positionEncoding": encoding,
        "textDocumentSync": {"openClose": True, "change": 1},
        "definitionProvider": True,
        "referencesProvider": True,
        "implementationProvider": True,
        "typeDefinitionProvider": True,
        "callHierarchyProvider": True,
        "typeHierarchyProvider": True,
    }


def location(uri, start=3, end=6):
    return {
        "uri": uri,
        "range": {
            "start": {"line": 0, "character": start},
            "end": {"line": 0, "character": end},
        },
    }


def link(uri):
    target = location(uri)
    return {
        "targetUri": target["uri"],
        "targetRange": target["range"],
        "targetSelectionRange": target["range"],
    }


def hierarchy_item(uri, name="symbol"):
    return {
        "name": name,
        "kind": 12,
        "uri": uri,
        "range": location(uri)["range"],
        "selectionRange": location(uri)["range"],
        "data": {"token": "prepared"},
    }


class Server:
    def __init__(self, args):
        self.mode = args.mode
        self.external_uri = args.external_uri
        self.documents = {}
        self.versions = {}
        self.root_uri = None
        self.initialized = False
        self.deferred = None
        self.events = None
        if args.event_port is not None:
            self.events = socket.create_connection(("127.0.0.1", args.event_port))

    def event(self):
        self.events.sendall(b"request\n")

    def uri(self):
        return next(iter(self.documents))

    def handle(self, message):
        method = message.get("method")
        if "id" in message and method is None:
            return
        if method == "initialize":
            self.root_uri = message["params"]["workspaceFolders"][0]["uri"]
            response = {"capabilities": capabilities(self.mode)}
            if self.mode in ("ready", "closed-during-load"):
                response["serverInfo"] = {"name": "rust-analyzer"}
                self.status_enabled = message["params"]["capabilities"].get(
                    "experimental", {}
                ).get("serverStatusNotification") is True
            result(message, response)
        elif method == "initialized":
            self.initialized = True
            if self.mode in ("ready", "closed-during-load") and self.status_enabled:
                self.send_status(False)
                if self.mode == "closed-during-load":
                    self.send_status("true")
                    raise SystemExit(0)
                self.send_status(True)
        elif method == "textDocument/didOpen":
            document = message["params"]["textDocument"]
            if document["version"] != 1:
                raise ValueError("didOpen version")
            self.documents[document["uri"]] = document["text"]
            self.versions[document["uri"]] = 1
        elif method == "textDocument/didChange":
            document = message["params"]["textDocument"]
            uri = document["uri"]
            if document["version"] != self.versions[uri] + 1:
                raise ValueError("didChange version")
            self.versions[uri] = document["version"]
            self.documents[uri] = message["params"]["contentChanges"][0]["text"]
            if self.deferred is not None and self.mode == "stale":
                request = self.deferred
                self.deferred = None
                result(request, [location(uri)])
        elif method == "textDocument/didClose":
            uri = message["params"]["textDocument"]["uri"]
            self.documents.pop(uri)
            self.versions.pop(uri)
        elif method == "$/cancelRequest":
            request = self.deferred
            self.deferred = None
            send({
                "jsonrpc": "2.0",
                "id": request["id"],
                "error": {"code": -32800, "message": "cancelled"},
            })
        elif method == "shutdown":
            if not self.initialized or self.documents:
                raise ValueError("lifecycle or document sequence")
            result(message, None)
        elif method == "exit":
            raise SystemExit(0)
        elif "id" in message:
            self.request(message)

    def send_status(self, quiescent):
        send({
            "jsonrpc": "2.0",
            "method": "experimental/serverStatus",
            "params": {"health": "ok", "quiescent": quiescent},
        })

    def request(self, message):
        method = message["method"]
        uri = self.uri()
        if self.mode in ("stale", "cancel") and method == "textDocument/definition":
            self.deferred = message
            self.event()
        elif method == "textDocument/definition" and self.mode == "utf16":
            position = message["params"]["position"]
            result(message, {"uri": uri, "range": {"start": position, "end": position}})
        elif method == "textDocument/definition":
            result(message, [location(uri), location(self.external_uri, 3, 11)])
        elif method == "textDocument/references":
            result(message, [location(uri)])
        elif method == "textDocument/implementation":
            result(message, [link(uri)])
        elif method == "textDocument/typeDefinition":
            result(message, [link(self.external_uri)])
        elif method == "textDocument/prepareCallHierarchy":
            prepared = uri + ".caller" if self.mode == "utf16" else uri
            result(message, [hierarchy_item(prepared)])
        elif method in ("callHierarchy/incomingCalls", "callHierarchy/outgoingCalls"):
            if message["params"]["item"]["data"] != {"token": "prepared"}:
                raise ValueError("call hierarchy data")
            incoming = method == "callHierarchy/incomingCalls"
            target = hierarchy_item(self.external_uri if incoming else uri)
            ranges = []
            if self.mode == "utf16":
                ranges = [location(uri, start, start + 3)["range"] for start in (13, 20)]
            elif self.mode == "nested-calls" and not incoming:
                ranges = [
                    {"start": {"line": 3, "character": start},
                     "end": {"line": 3, "character": start + 3}}
                    for start in (8, 15)
                ]
            result(message, [{"from" if incoming else "to": target, "fromRanges": ranges}])
        elif method == "textDocument/prepareTypeHierarchy":
            result(message, [hierarchy_item(uri)])
        elif method == "typeHierarchy/supertypes":
            result(message, [hierarchy_item(self.external_uri)])
        elif method == "typeHierarchy/subtypes":
            result(message, [hierarchy_item(uri)])
        else:
            send({
                "jsonrpc": "2.0",
                "id": message["id"],
                "error": {"code": -32601, "message": method},
            })


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", required=True)
    parser.add_argument("--external-uri", required=True)
    parser.add_argument("--event-port", type=int)
    args = parser.parse_args()
    server = Server(args)
    if args.mode == "sandbox-probe":
        subprocess.run(
            ["/bin/sh", "-euc",
             'target=${CARGO_TARGET_DIR:-target}; '
             '! /usr/bin/touch Cargo.lock; /bin/mkdir -p "$target"; '
             '! /usr/bin/touch Cargo.toml; '
             '! /usr/bin/touch "$CARGO_HOME/config.toml"; '
             '/bin/mkdir -p "$CARGO_HOME/registry/src/allocator-api2-0.2.21"; '
             '/usr/bin/touch "$target/descendant-probe"'],
            check=True,
        )
    while True:
        frame = read_frame()
        if frame is None:
            raise SystemExit(2)
        server.handle(frame)


if __name__ == "__main__":
    main()
