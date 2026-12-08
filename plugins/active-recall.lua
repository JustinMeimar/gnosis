-- Flashcards as notes: each `<dir>/<deck>/<question>.md` is a card whose body
-- is the answer. Enter or r quizzes a deck, n adds a card, o opens the deck.

local DAY = 86400

local config = ...

local root = config.dir .. "/"

local function today()
  return os.date("%Y-%m-%d")
end

local function cards(ctx, folder)
  local found = {}
  for _, path in ipairs(ctx.list()) do
    if path:sub(1, #folder) == folder and path:match("%.md$") then
      found[#found + 1] = path
    end
  end
  return found
end

local function due(boxes, path)
  local entry = boxes[path]
  return not entry or entry.due <= today()
end

local function shuffle(list)
  for i = #list, 2, -1 do
    local j = math.random(i)
    list[i], list[j] = list[j], list[i]
  end
  return list
end

local function quiz(ctx, folder)
  folder = folder or root
  local boxes = ctx.load("boxes") or {}
  local queue = {}
  for _, path in ipairs(cards(ctx, folder)) do
    if due(boxes, path) then
      queue[#queue + 1] = path
    end
  end
  for i, path in ipairs(shuffle(queue)) do
    if i > config.per_session then
      break
    end
    local question = path:match("([^/]+)%.md$")
    local answer = ctx.read(path):match("^%s*(.-)%s*$")
    local attempt = ctx.ask(question)
    local verdict = ctx.ask(("%s\n\nyou:    %s\nanswer: %s\n\ncorrect? y/n"):format(question, attempt, answer))
    local entry = boxes[path] or { box = 1 }
    entry.box = verdict:lower():sub(1, 1) == "y" and math.min(entry.box + 1, #config.intervals) or 1
    entry.due = os.date("%Y-%m-%d", os.time() + config.intervals[entry.box] * DAY)
    boxes[path] = entry
    ctx.save("boxes", boxes)
  end
end

local function new(ctx, folder)
  folder = folder or root
  local question = ctx.ask(("new card in %s"):format(folder))
  if question == "" then
    return
  end
  local path = folder .. question .. ".md"
  if not ctx.stat(path) then
    ctx.write(path, "")
  end
  ctx.open(path)
end

local function decks(ctx)
  local boxes = ctx.load("boxes") or {}
  local counts, names = {}, {}
  for _, path in ipairs(cards(ctx, root)) do
    local folder = path:match("^(.*/)")
    if not counts[folder] then
      counts[folder] = { due = 0, total = 0 }
      names[#names + 1] = folder
    end
    local count = counts[folder]
    count.total = count.total + 1
    if due(boxes, path) then
      count.due = count.due + 1
    end
  end
  table.sort(names)
  return names, counts
end

return {
  commands = {
    quiz = quiz,
    new = new,
    open = function(ctx, folder)
      ctx.open(folder or root)
    end,
  },

  activate = quiz,

  widget = function(ctx)
    local names, counts = decks(ctx)
    local lines, due_total = {}, 0
    for _, folder in ipairs(names) do
      local count = counts[folder]
      due_total = due_total + count.due
      local label = folder == root and "·" or folder:sub(#root + 1, -2)
      lines[#lines + 1] = {
        text = ("%-16s %2d due · %d"):format(label, count.due, count.total),
        value = folder,
        style = count.due == 0 and "dim" or nil,
      }
    end
    if #lines == 0 then
      lines[1] = { text = ("no cards in %s · n to add"):format(config.dir), style = "dim" }
    end
    return { title = ("recall · %d due"):format(due_total), lines = lines }
  end,
}
