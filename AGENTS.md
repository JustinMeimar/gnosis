The program must have a functional core and push all IO and side effects to
the edges: All side effects — filesystem I/O, subprocess spawning, env var
reads, sysfs reads, printing — belong at the edges of the application. The
interior should be pure: stateless functions that take data in and return
data out, with no hidden syscalls or mutation.

Concretely:

- Constructors must not do I/O. If a struct needs system state, the
  caller gathers it and passes it in.

- Prefer well-named verb types (Run, Environment) that carry pure
  state between pipeline stages. The types are the finite state
  machine; side effects happen at transitions between states, not
  inside them.

- Format functions return data (Vec<String>, BTreeMap), not print.
  The shell decides how to present.

- Keep impure orchestration thin: load, gather, call pure logic,
  write results. Each step is visible at the call site.

Rules:

- Do not edit README.md
- Do not introduce tests in source unless explicitly instructed
- Do not spew verbose comments. Well described variable, method and type
  names should provide sufficient context to understand the intention. 
- No gaps between `use crate` imports. Compact please.

Golden Rules:

- Do not optimize or eagerly anticipate problems before they occur.
  Always pursue the dumbest, simplet, lowest perplexity solution.
  There is a good change it will work fine. If it doesn't work, then
  we can consider more sophisticated means.

- Do not create complexity to preserve backwards compatability unless
  explicitly asked to. Subtractive solutions to problems are fine, and
  often prefered, provided we can trivally upgrade the consumers of APIs
  (which are usually plugins).

Project Specific Rules:

- We ought to keep a lean, functional core on the host/runtime side. It's
  only jobs are to ensure the plugin lifecycle and manage metadata. 

