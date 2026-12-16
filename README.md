<p align="center">
  <img src="packaging/macos/CodeView.png" width="96" height="96" alt="CodeView icon">
</p>
    
# CodeView

CodeView is a desktop code viewer that shows your codebase at a glance.
It maps files, folders, and their dependencies on an interactive canvas.
You can see how the parts fit together before you read the code.

⚠️ **Status:** CodeView is in development.

## 🧭 Explore an unfamiliar codebase

Suppose you need to trace an error in a project you do not know.
You have the error message, but you do not know where to start.

1. Open a local folder or Git repository.
2. Search the code for the error message.
3. Focus on the matching file to see its dependencies on the canvas.
4. Read the function that reports the error.
5. Follow the calls to see how execution reaches that function.

With a compatible language server, CodeView can show definitions, references, implementations, and calls in both directions.
The available actions depend on the language server.

## 🔍 See what changed

Review local changes or compare two Git revisions.
The map shows where the changes belong in the project.
The diff shows which lines changed.
Use the commit history to trace when a change first appeared.

## 📌 Keep your place

You can open several folders in one workspace to explore related projects together.
Save a view to return to the same part of the map.
Use notes to record what you learned and which questions remain.

## 🧩 Supported languages and formats

CodeView includes local analysis for the following languages and files:

- **Programming languages:** C#, Go, JavaScript, Python, Rust, and TypeScript, including TSX.
- **Shell scripts:** Bash (`.sh` and `.bash`).
- **Markup:** HTML and Markdown.
- **Project configuration:** `tsconfig.json`, `jsconfig.json`, and variants such as `tsconfig.build.json`.

## 🔒 Privacy

**CodeView collects no telemetry.** It analyzes your code on your computer.
It does not upload your source code or project data to a remote server.
You do not need an account or an internet connection to explore a local project.

Update checks send the CodeView version, operating system, and processor architecture to the update server.
CodeView also uses the network to download optional language servers.
