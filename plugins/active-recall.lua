-- Flashcards as notes: each `<dir>/<date>_<time>.md` holds `key:` and `tags:`
-- fields, a `---` line, then the answer. Tags outside the `tags` setting are
-- ignored. Enter or r quizzes a tag, n writes a blank card and opens it, o
-- opens the directory.

local DAY = 86400

local config = ...

local root = config.dir .. "/"
local TEMPLATE = "key: \ntags: \n---\n"

local allowed = {}
for _, tag in ipairs(config.tags) do
  allowed[tag] = true
end

local function today()
  return os.date("%Y-%m-%d")
end

local function parse(text)
  local head, body = text:match("^(.-)\n%-%-%-\n?(.*)$")
  if not head then
    return nil
  end
  local card = { tags = {}, answer = body:match("^%s*(.-)%s*$") }
  for line in head:gmatch("[^\n]+") do
    local field, value = line:match("^(%w+):%s*(.-)%s*$")
    if field == "key" then
      card.key = value
    elseif field == "tags" then
      for tag in value:gmatch("[^,%s]+") do
        card.tags[tag] = allowed[tag]
      end
    end
  end
  if card.key and card.key ~= "" then
    return card
  end
end

local function cards(ctx)
  local found = {}
  for _, path in ipairs(ctx.list()) do
    local name = path:sub(1, #root) == root and path:sub(#root + 1)
    if name and name:match("^[^/]+%.md$") then
      local card = parse(ctx.read(path))
      if card then
        card.path = path
        found[#found + 1] = card
      end
    end
  end
  return found
end

local function due(boxes, card)
  local entry = boxes[card.path]
  return not entry or entry.due <= today()
end

local function shuffle(list)
  for i = #list, 2, -1 do
    local j = math.random(i)
    list[i], list[j] = list[j], list[i]
  end
  return list
end

local function quiz(ctx, tag)
  local boxes = ctx.load("boxes") or {}
  local queue = {}
  for _, card in ipairs(cards(ctx)) do
    if (not tag or card.tags[tag]) and due(boxes, card) then
      queue[#queue + 1] = card
    end
  end
  for i, card in ipairs(shuffle(queue)) do
    if i > config.per_session then
      break
    end
    local attempt = ctx.ask(card.key)
    local verdict = ctx.ask(("%s\n\nyou:    %s\nanswer: %s\n\ncorrect? y/n"):format(card.key, attempt, card.answer))
    local entry = boxes[card.path] or { box = 1 }
    entry.box = verdict:lower():sub(1, 1) == "y" and math.min(entry.box + 1, #config.intervals) or 1
    entry.due = os.date("%Y-%m-%d", os.time() + config.intervals[entry.box] * DAY)
    boxes[card.path] = entry
    ctx.save("boxes", boxes)
  end
end

local function new(ctx)
  local path = root .. os.date("%Y-%m-%d_%H-%M-%S") .. ".md"
  ctx.write(path, TEMPLATE)
  ctx.open(path)
  if not parse(ctx.read(path)) then
    ctx.remove(path)
  end
end

local function tally(ctx)
  local boxes = ctx.load("boxes") or {}
  local counts, tags = {}, {}
  for _, card in ipairs(cards(ctx)) do
    for tag in pairs(card.tags) do
      if not counts[tag] then
        counts[tag] = { due = 0, total = 0 }
        tags[#tags + 1] = tag
      end
      counts[tag].total = counts[tag].total + 1
      if due(boxes, card) then
        counts[tag].due = counts[tag].due + 1
      end
    end
  end
  table.sort(tags)
  return tags, counts
end

return {
  commands = {
    quiz = quiz,
    new = new,
    open = function(ctx)
      ctx.open(config.dir)
    end,
  },

  activate = quiz,

  widget = function(ctx)
    local tags, counts = tally(ctx)
    local lines, due_total = {}, 0
    for _, tag in ipairs(tags) do
      local count = counts[tag]
      due_total = due_total + count.due
      lines[#lines + 1] = {
        text = ("%-16s %2d due · %d"):format(tag, count.due, count.total),
        value = tag,
        style = count.due == 0 and "dim" or nil,
      }
    end
    if #lines == 0 then
      lines[1] = { text = ("no cards in %s · n to add"):format(config.dir), style = "dim" }
    end
    return { title = ("recall · %d due"):format(due_total), lines = lines }
  end,
}
