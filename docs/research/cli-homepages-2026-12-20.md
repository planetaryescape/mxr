# Show a useful search before asking for an account

On 20 December 2026 we compared [mxr.sh](https://mxr.sh/) with 12 developer tools. We looked at what visitors can try, what they need to install and how they can check a performance claim. Each linked project had more than 20,000 GitHub stars when we checked. That threshold helped us pick familiar tools. The design judgments below come from the pages themselves.

## One example connects the command to the result

| Reference | What a visitor sees | What to keep in mxr |
| --- | --- | --- |
| [GitHub CLI](https://cli.github.com/) · [source](https://github.com/cli/cli) | A copyable Homebrew command and terminal output from GitHub tasks. | Put one install command next to a useful search. Let visitors copy each separately. |
| [Atuin](https://atuin.sh/) · [source](https://github.com/atuinsh/atuin) | A history search leads into resuming a session. | Carry the selected search from the envelope into the local walkthrough. |
| [Nushell](https://www.nushell.sh/) · [source](https://github.com/nushell/nushell) | A familiar directory listing shows how structured data works. | Show the subjects from the JSON and name the field that produced them. |
| [Zellij](https://zellij.dev/) · [source](https://github.com/zellij-org/zellij) | A photo project fills the terminal panes with related tasks. | Follow the same failed build through the CLI, Raycast and the agent. |
| [mise](https://mise.jdx.dev/) · [source](https://github.com/jdx/mise) | One project file connects tool versions, environment variables and tasks. | Show how one synced mailbox supplies several clients. Link to the API beside the examples. |
| [Ollama](https://ollama.com/) · [source](https://github.com/ollama/ollama) | Everyday tasks give the visitor a reason to download the tool. | Offer a choice of failed builds, replies owed or receipts before explaining the engine. |

## Keep the first run short

| Reference | What a visitor sees | What to keep in mxr |
| --- | --- | --- |
| [Starship](https://starship.rs/) · [source](https://github.com/starship/starship) | Installation and shell setup are separate steps. | Separate installing mxr, trying sample mail and connecting an account. |
| [Oh My Posh](https://ohmyposh.dev/) · [source](https://github.com/JanDeDobbeleer/oh-my-posh) | Different operating systems get distinct commands. | Name the platform for Homebrew. Link to the other install options beside the command. |
| [Deno](https://deno.com/) · [source](https://github.com/denoland/deno) | A single command installs the runtime. Examples show what works immediately. | Let the first search write JSON with mxr alone. Introduce jq only for the optional text export. |
| [Biome](https://biomejs.dev/) · [source](https://github.com/biomejs/biome) | The playground gives visitors a way to try the tool before installing it. | Keep the client previews usable with a keyboard and sample messages. |

## Compare the same work

| Reference | What a visitor sees | What to keep in mxr |
| --- | --- | --- |
| [Bun](https://bun.sh/) · [source](https://github.com/oven-sh/bun) | Each chart names the task, such as installing a Next.js app, and identifies warm runs. | Name the search, output and index state. Keep message and thread timings separate. |
| [pnpm](https://pnpm.io/) · [source](https://github.com/pnpm/pnpm) | Separate results show how cached packages change installation times. The full benchmarks are one click away. | Link the measured times to the account size, run counts, quota limit and [recorded totals](gmail-search-2026-12-13.json). |

## What we checked on mxr.sh

At 1366 × 820 and 390 × 844, the page fit the viewport and the images loaded. The wide layout showed the Homebrew command next to the envelope. The phone layout put the command in the walkthrough and kept the result visible. The client previews used web controls.

The [search guide](https://mxr.sh/guides/search/#gmail-message-search) reports 500 matched message searches against gog after sync. It also reports the separate 357 completed thread searches with Gmail MCP and gog. Google’s daily quota stopped that test early. Neither test measures the delay before new mail reaches the local index.
