-- Lists the vault's most recently modified notes.

local config = settings { count = 10, pattern = "%.md$" }

local UNITS = { { "w", 604800 }, { "d", 86400 }, { "h", 3600 }, { "m", 60 } }

local function recent(g, count)
  local found = {}
  for _, path in ipairs(g.files.list()) do
    if path:match(config.pattern) then
      found[#found + 1] = { path = path, modified = g.files.stat(path).modified }
    end
  end
  table.sort(found, function(a, b) return a.modified > b.modified end)
  local paths = {}
  for i = 1, math.min(count or config.count, #found) do
    paths[i] = found[i]
  end
  return paths
end

-- "Projects/gnosis/notes/design.md" -> "P/g/notes/design.md"
local function abbreviate(path)
  local parts = {}
  for part in path:gmatch("[^/]+") do
    parts[#parts + 1] = part
  end
  for i = 1, #parts - 2 do
    parts[i] = parts[i]:match(utf8.charpattern)
  end
  return table.concat(parts, "/")
end

local function age(seconds)
  for _, unit in ipairs(UNITS) do
    if seconds >= unit[2] then
      return ("%d%s"):format(seconds // unit[2], unit[1])
    end
  end
  return "now"
end

local function paths(files)
  local list = {}
  for i, file in ipairs(files) do
    list[i] = file.path
  end
  return list
end

local function pick(g)
  local files = recent(g)
  if #files == 0 then
    return "no notes yet"
  end
  g.open(g.choose("open a recent note", paths(files)))
end

return {
  activate = function(g, path)
    if path then
      g.open(path)
    else
      return pick(g)
    end
  end,

  commands = {
    list = {
      help = "print recently modified notes, newest first [count]",
      run = function(g, count)
        return paths(recent(g, tonumber(count)))
      end,
    },
    open = { help = "choose a recent note and open it", key = "o", run = pick },
  },

  widget = function(g)
    local now = os.time()
    local items = {}
    for i, file in ipairs(recent(g)) do
      items[i] = {
        text = ("%4s  %s"):format(age(now - file.modified), abbreviate(file.path)),
        value = file.path,
      }
    end
    return { kind = "list", title = "recent", items = items }
  end,
}
