-- Searches the whole vault from anywhere: `/` opens a picker that ranks notes
-- by name, then path, then content, and opens the one chosen. `search <query>`
-- prints the matches instead.

local config = ...

local function notes(ctx)
  local found = {}
  for _, path in ipairs(ctx.list()) do
    local name = path:match("([^/]+)%.md$")
    if name then
      found[#found + 1] = { path = path, lower = path:lower(), name = name:lower() }
    end
  end
  return found
end

local function fuzzy(text, word)
  local at = 1
  for char in word:gmatch(utf8.charpattern) do
    at = text:find(char, at, true)
    if not at then
      return false
    end
    at = at + #char
  end
  return true
end

-- Lower is better; nil when the word appears nowhere. Bodies are read once,
-- on the first query that needs them.
local function tier(ctx, note, word)
  local start = note.name:find(word, 1, true)
  if start == 1 then return 1 end
  if start then return 2 end
  if fuzzy(note.name, word) then return 3 end
  if note.lower:find(word, 1, true) then return 4 end
  note.text = note.text or ctx.read(note.path):lower()
  if note.text:find(word, 1, true) then return 5 end
end

-- Every word must match; a note ranks by its weakest word.
local function rank(ctx, found, query)
  local hits = {}
  for _, note in ipairs(found) do
    local worst = 0
    for word in query:lower():gmatch("%S+") do
      local matched = tier(ctx, note, word)
      if not matched then
        worst = nil
        break
      end
      worst = math.max(worst, matched)
    end
    if worst then
      hits[#hits + 1] = { path = note.path, tier = worst }
    end
  end
  table.sort(hits, function(a, b)
    if a.tier ~= b.tier then
      return a.tier < b.tier
    end
    return a.path < b.path
  end)
  local paths = {}
  for i = 1, math.min(#hits, config.limit) do
    paths[i] = hits[i].path
  end
  return paths
end

return {
  commands = {
    search = function(ctx, ...)
      local found = notes(ctx)
      local query = table.concat({ ... }, " ")
      if query ~= "" then
        return rank(ctx, found, query)
      end
      ctx.open(ctx.choose("search", function(typed)
        return rank(ctx, found, typed)
      end))
    end,
  },
}
