# Built-in assistant

The **AI** button in the editor opens a chat that builds and changes the open scene. It runs a command line assistant that you have installed, with the account you are signed in to there. The editor itself has no AI account and sends nothing.

| Program | Install and sign in first |
| --- | --- |
| Claude Code | `claude` |
| Codex | `codex` |
| OpenCode | `opencode` |

The list **Model** shows the models of the selected program. **Default** leaves the choice to the program. The editor remembers the choice for each program.

## What you see

- A card lists the real steps of a model: blocking it out, adding the parts, rounding edges, painting, ageing, checking and placing it. Steps without work are marked with a dash.
- A frame with a label surrounds the object in the scene while it grows.
- The task in the lower right corner shows what runs, for how long, and the last actions.
- **Follow AI** turns the view to what is being made. **Stop** ends the program and removes an unfinished model.
- Everything from one message is one undo step.

Models are saved as `assets/ai/<name>.glb` in the project.

## What it can reach

The program starts in an empty folder without a shell, file access or web access. It only gets these tools of the editor, over a connection on this computer that is protected by a random token: read the scene, look at it, build a model from parts, add, edit and delete objects, set light and snow, and turn the view.

## Modular models from Meshy

With a key from [meshy.ai](https://www.meshy.ai) the assistant can also generate modular kit pieces: walls, corners, floors, stairs, roof and door sections. Copy the key and choose **Edit > Preferences > AI > Paste key from clipboard**. The key is stored for your user only, on Windows encrypted by the system. The environment variable `MESHY_API_KEY` works too.

Each piece costs 30 Meshy credits, and the editor asks before each one. Sides are multiples of 0.25 m, and the piece is fitted to that size exactly, so that copies join. Meshy needs a plan with API access.

## From the command line

```sh
cairn-editor --project <folder> --ask "Build a small post office" --ask-with codex
```

`--ask` can be repeated. The messages are sent one after the other.
