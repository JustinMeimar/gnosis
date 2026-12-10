-- Dated notes: every folder under `dir` is a variant. `new <variant> [subdir]
-- [-t tag,...]` seeds a note from the nearest jot.template and drops it again
-- if it is left unchanged. The widget lists every folder of notes by its
-- newest note; enter jots in one, n starts a new variant.

local DEFAULT_TEMPLATE = '---\ntitle: ""\ntags: []\n---\n\n'
local STAMP = "%m-%d-%Y_%H-%M"
local UNITS = { { "w", 604800 }, { "d", 86400 }, { "h", 3600 }, { "m", 60 } }

local config = ...

local root = config.dir .. "/"

local function notes(ctx, folder)
  local found = {}
  for _, path in ipairs(ctx.list()) do
    if path:sub(1, #folder) == folder and path:match("%.md$") then
      found[#found + 1] = path
    end
  end
  return found
end

local function variants(ctx)
  local seen, names = {}, {}
  for _, path in ipairs(ctx.list()) do
    local name = path:sub(1, #root) == root and path:sub(#root + 1):match("^([^/]+)/")
    if name and not seen[name] then
      seen[name] = true
      names[#names + 1] = name
    end
  end
  table.sort(names)
  return names
end

local function template(ctx, folder)
  while folder:sub(1, #root) == root do
    if ctx.stat(folder .. "jot.template") then
      return ctx.read(folder .. "jot.template")
    end
    folder = folder:match("^(.*/)[^/]+/$") or ""
  end
  return DEFAULT_TEMPLATE
end

local function tagged(text, tags)
  if #tags == 0 then
    return text
  end
  local quoted = {}
  for i, tag in ipairs(tags) do
    quoted[i] = ("%q"):format(tag)
  end
  local line = ("tags: [%s]"):format(table.concat(quoted, ", "))
  local header, body = text:match("^%-%-%-\n(.-\n?)%-%-%-\n(.*)$")
  if not header then
    return ("---\n%s\n---\n\n%s"):format(line, text)
  end
  local replaced, count = header:gsub("tags:[^\n]*", function() return line end, 1)
  if count == 0 then
    replaced = replaced .. line .. "\n"
  end
  return ("---\n%s---\n%s"):format(replaced, body)
end

local function sort_key(path)
  local m, d, y, H, M = path:match("(%d%d)%-(%d%d)%-(%d%d%d%d)_(%d%d)%-(%d%d)%.md$")
  return m and (y .. m .. d .. H .. M) or path
end

local function jot(ctx, folder, tags)
  local path = folder .. os.date(STAMP) .. ".md"
  if ctx.stat(path) then
    ctx.open(path)
    return { path }
  end
  local seed = tagged(template(ctx, folder), tags)
  ctx.write(path, seed)
  ctx.open(path)
  if ctx.read(path) == seed then
    ctx.remove(path)
    return
  end
  return { path }
end

local function new(ctx, variant, ...)
  local args, subdir, tags = { ... }, nil, {}
  local i = 1
  while i <= #args do
    if args[i] == "-t" or args[i] == "--tag" then
      for tag in (args[i + 1] or ""):gmatch("[^,]+") do
        tags[#tags + 1] = tag
      end
      i = i + 2
    else
      subdir = subdir or args[i]
      i = i + 1
    end
  end
  if not variant then
    variant = ctx.choose("variant", variants(ctx))
  end
  local known = false
  for _, name in ipairs(variants(ctx)) do
    known = known or name == variant
  end
  if not known and ctx.ask(("create variant %s? y/n"):format(variant)):lower():sub(1, 1) ~= "y" then
    return
  end
  return jot(ctx, root .. variant .. "/" .. (subdir and subdir .. "/" or ""), tags)
end

local function variant(ctx)
  local name = ctx.ask("new variant")
  if name ~= "" then
    return jot(ctx, root .. name .. "/", {})
  end
end

local function age(seconds)
  for _, unit in ipairs(UNITS) do
    if seconds >= unit[2] then
      return ("%d%s"):format(seconds // unit[2], unit[1])
    end
  end
  return "now"
end

-- Folders under `root` holding notes, by their newest note, most recent first.
local function recent(ctx)
  local latest = {}
  for _, path in ipairs(notes(ctx, root)) do
    local name = path:sub(#root + 1):match("^(.+)/[^/]+$")
    if name then
      local modified = ctx.stat(path).modified
      local entry = latest[name] or { name = name, modified = 0, count = 0 }
      entry.modified = math.max(entry.modified, modified)
      entry.count = entry.count + 1
      latest[name] = entry
    end
  end
  local sorted = {}
  for _, entry in pairs(latest) do
    sorted[#sorted + 1] = entry
  end
  table.sort(sorted, function(a, b) return a.modified > b.modified end)
  return sorted
end

local function list(ctx, limit)
  limit = tonumber(limit) or 5
  local lines = {}
  for _, variant in ipairs(variants(ctx)) do
    local folder = root .. variant .. "/"
    local found = notes(ctx, folder)
    table.sort(found, function(a, b) return sort_key(a) > sort_key(b) end)
    lines[#lines + 1] = ("%s %s (%d)"):format(variant, ("-"):rep(math.max(16 - utf8.len(variant), 2)), #found)
    local shown = math.min(#found, limit)
    for n = 1, shown do
      lines[#lines + 1] = ("%s %s"):format(n == shown and "└──" or "├──", found[n]:sub(#folder + 1))
    end
  end
  return lines
end

local function search(ctx, key)
  local needle = (key or ctx.ask("search")):lower()
  local tag_hits, body_hits = {}, {}
  for _, path in ipairs(notes(ctx, root)) do
    local text = ctx.read(path)
    local tags = text:match("^%-%-%-\n.-tags:%s*%[([^\n]*)%]") or ""
    if tags:lower():find(needle, 1, true) then
      tag_hits[#tag_hits + 1] = "[tag] " .. path
    elseif path:lower():find(needle, 1, true) or text:lower():find(needle, 1, true) then
      body_hits[#body_hits + 1] = "      " .. path
    end
  end
  for _, hit in ipairs(body_hits) do
    tag_hits[#tag_hits + 1] = hit
  end
  return #tag_hits > 0 and tag_hits or { "no matches" }
end

return {
  commands = {
    new = new,
    variant = variant,
    list = list,
    search = search,
    open = function(ctx)
      ctx.open(config.dir)
    end,
  },

  activate = function(ctx, folder)
    if folder then
      return jot(ctx, root .. folder .. "/", {})
    end
    return new(ctx)
  end,

  widget = function(ctx)
    local now = os.time()
    local lines = {}
    for i, entry in ipairs(recent(ctx)) do
      lines[i] = {
        { text = ("%4s  "):format(age(now - entry.modified)), style = "dim" },
        { text = entry.name, value = entry.name },
        { text = (" · %d"):format(entry.count), style = "dim" },
      }
    end
    if #lines == 0 then
      lines[1] = { text = "no jots yet · n to start one", style = "dim" }
    end
    return { title = "jot", lines = lines, height = config.height }
  end,
}
