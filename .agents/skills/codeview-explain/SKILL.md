---
name: codeview-explain
description: Explain code or code changes with a CodeView note and linked evidence. Use for execution paths, error handling, and comparisons between code versions.
---

# Explain code with CodeView

## Find the evidence

1. Identify the question and its scope. Use `read_selection` when the user's selection can identify the code.
2. For a change question, obtain the diff and identify both compared versions. Use an available diff source. If the diff is unavailable, ask the user for it. Don't infer old behavior from current code.
3. Use `read_graph` to find relevant files. Read each link in the execution path with `read_file`, including callers in unchanged files. Read both versions for a comparison.
4. Follow calls and conditions in execution order. Distinguish direct calls from indirect paths. An import alone doesn't prove a call.
5. Record each conclusion with its supporting file and fragment. Mark any missing evidence or unresolved call as unconfirmed. Don't present an unconfirmed path as fact.

## Write and show the note

1. Write the explanation in the user's language. Apply `asd-ste100` for English or `asd-ste100-ru` for Russian.
2. Place each evidence link next to the conclusion it supports. Use `codeview://` links to the relevant line or symbol. Include the root and path in each link.
3. For a comparison, identify the old and new versions. Show the relevant code from both versions and the unchanged caller. Link each conclusion to evidence from the correct version. If a version can't be linked, show its supplied excerpt and source, and mark the link as unavailable. Don't link a current file as evidence of an old version.
4. Publish the note with `publish_note`. Include only files needed for the explanation in `files`.
5. To show part of a file, use the opaque `version` returned by `read_file`. Set `fragments` to the required symbols or 1-based inclusive line ranges. A file without `fragments` appears in full.
6. If a file changed since its read, read it again. Recheck the evidence and fragments against the new version before publishing or updating the note.
7. Call `show_note_files` with the note `id`. If it reports a stale file, read that file again. Recheck its evidence and fragments. Call `update_note` with refreshed `files` and versions. Then retry `show_note_files`.
8. If the available MCP doesn't support fragments, omit them and use links in the note. Don't claim that the canvas hides unrelated code.

For example, link a line as `[syncProject call](codeview://ROOT/src/sync.ts#L2)` and a symbol as `[onTimer](codeview://ROOT/src/sync.ts#symbol=onTimer)`. Replace `ROOT` and the path with the actual values.

Use entries such as `{"root":"ROOT","path":"src/sync.ts","version":"VERSION","fragments":[{"symbol":"onTimer"},{"start":1,"end":3}]}`. Replace these values with the actual root, path, and version from the tool results. The version is opaque. Don't construct or change it.

## Check the result

Check that every conclusion has adjacent evidence. Identify any evidence that is missing or can't be linked. Check that the selected files and fragments support the question without adding unrelated paths.
