-- Backs the vault up to GitHub as an encrypted tarball (`just sync <key>` in the
-- repo above the vault), and shows how stale that backup is.

local config = ...

local UNITS = { { "w", 604800 }, { "d", 86400 }, { "h", 3600 }, { "m", 60 } }

local function age(seconds)
  for _, unit in ipairs(UNITS) do
    if seconds >= unit[2] then
      return ("%d%s ago"):format(seconds // unit[2], unit[1])
    end
  end
  return "just now"
end

local function git(ctx, ...)
  local result = ctx.run({ "git", ... })
  if result.status ~= 0 then
    error(("git %s: %s"):format(table.concat({ ... }, " "), result.stderr), 0)
  end
  return (result.stdout:gsub("%s+$", ""))
end

local function unsynced(ctx, since)
  local changed = {}
  for _, path in ipairs(ctx.list()) do
    local modified = ctx.stat(path).modified
    if modified > since then
      changed[#changed + 1] = { path = path, modified = modified }
    end
  end
  return changed
end

local function status(ctx)
  local last = tonumber(git(ctx, "log", "-1", "--format=%ct"))
  return {
    last = last,
    unpushed = tonumber(git(ctx, "rev-list", "--count", "origin/main..HEAD")),
    changed = unsynced(ctx, last),
  }
end

local function step(ctx, argv)
  local result = ctx.run(argv)
  if result.status ~= 0 then
    error(("%s failed: %s"):format(table.concat(argv, " "), result.stderr), 0)
  end
end

local function sync(ctx)
  step(ctx, { "just", "sync", config.key })
  step(ctx, { "git", "commit", "-am", "sync" })
  if ctx.attach({ "git", "push", "origin", "HEAD" }) ~= 0 then
    error("git push failed", 0)
  end
  return "synced"
end

local function plural(count, noun)
  return ("%d %s%s"):format(count, noun, count == 1 and "" or "s")
end

return {
  commands = {
    sync = sync,
    status = function(ctx)
      local state = status(ctx)
      local lines = {
        ("last sync %s"):format(age(os.time() - state.last)),
        ("%s unsynced, %s unpushed"):format(plural(#state.changed, "file"), plural(state.unpushed, "commit")),
      }
      for _, file in ipairs(state.changed) do
        lines[#lines + 1] = file.path
      end
      return lines
    end,
  },
  activate = sync,

  widget = function(ctx)
    local now = os.time()
    local state = status(ctx)
    local lines = {
      {
        { text = "last     ", style = "dim" },
        { text = age(now - state.last), value = "sync", link = config.repo .. "/commits" },
      },
      {
        { text = "unsynced ", style = "dim" },
        { text = plural(#state.changed, "file"), style = #state.changed > 0 and "attention" or nil },
      },
    }
    if state.unpushed > 0 then
      lines[#lines + 1] = {
        { text = "unpushed ", style = "dim" },
        { text = plural(state.unpushed, "commit"), style = "attention" },
      }
    end
    return { title = "sync", lines = lines }
  end,
}
