-- Spaced repetition over `question :: answer` lines anywhere in the vault.

local DAY = 86400

local config = settings { intervals = { 1, 2, 4, 8, 16, 32 }, per_session = 5 }

local function cards(g)
  local found = {}
  for _, path in ipairs(g.files.list()) do
    if path:match("%.md$") then
      for line in g.files.read(path):gmatch("[^\n]+") do
        local q, a = line:match("^%s*(.-)%s*::%s*(.-)%s*$")
        if q and q ~= "" and a ~= "" then
          found[#found + 1] = { q = q, a = a }
        end
      end
    end
  end
  return found
end

local function due_cards(g, today)
  local boxes = g.state.get("boxes") or {}
  local due = {}
  for _, card in ipairs(cards(g)) do
    card.entry = boxes[card.q] or { box = 1, due = today }
    if card.entry.due <= today then
      due[#due + 1] = card
    end
  end
  return due, boxes
end

local function review(g)
  local today = os.date("%Y-%m-%d")
  local due, boxes = due_cards(g, today)
  local asked, correct = 0, 0
  for _, card in ipairs(due) do
    if asked == config.per_session then
      break
    end
    asked = asked + 1
    local entry = card.entry
    local attempt = g.ask(card.q)
    local verdict = g.ask(("%s\n\nyou:    %s\nanswer: %s\n\ncorrect? y/n"):format(card.q, attempt, card.a))
    if verdict:lower():sub(1, 1) == "y" then
      correct = correct + 1
      entry.box = math.min(entry.box + 1, #config.intervals)
    else
      entry.box = 1
    end
    entry.due = os.date("%Y-%m-%d", os.time() + config.intervals[entry.box] * DAY)
    boxes[card.q] = entry
  end
  g.state.set("boxes", boxes)
  if asked > 0 then
    local scores = g.state.get("scores") or {}
    scores[today] = correct / asked
    g.state.set("scores", scores)
  end
end

local function shift(g, months)
  g.state.set("month", math.min((g.state.get("month") or 0) + months, 0))
end

local function score_shade(score, date, today)
  if score then
    return 0.25 + 0.75 * score
  elseif date < today then
    return 0
  end
end

local function calendar(g)
  local scores = g.state.get("scores") or {}
  local now = os.date("*t")
  local first = os.date("*t", os.time { year = now.year, month = now.month + (g.state.get("month") or 0), day = 1, hour = 12 })
  local days = os.date("*t", os.time { year = first.year, month = first.month + 1, day = 0, hour = 12 }).day
  local today = os.date("%Y-%m-%d")
  local lines = { " S  M  T  W  T  F  S" }
  local week = {}
  for _ = 2, first.wday do
    week[#week + 1] = #week == 0 and "  " or "   "
  end
  for day = 1, days do
    local date = ("%04d-%02d-%02d"):format(first.year, first.month, day)
    if #week > 0 then
      week[#week + 1] = " "
    end
    week[#week + 1] = {
      text = ("%2d"):format(day),
      value = date,
      shade = score_shade(scores[date], date, today),
      style = date == today and "attention" or nil,
    }
    if (first.wday + day - 2) % 7 == 6 then
      lines[#lines + 1] = week
      week = {}
    end
  end
  if #week > 0 then
    lines[#lines + 1] = week
  end
  return { title = os.date("recall · %B %Y", os.time(first)), lines = lines }
end

return {
  every = "1d",

  run = review,

  commands = {
    quiz = { help = "review due cards now", key = "r", run = review },
    earlier = { help = "show the previous month", key = "[", run = function(g) shift(g, -1) end },
    later = { help = "show the next month", key = "]", run = function(g) shift(g, 1) end },
    due = {
      help = "list questions due today",
      run = function(g)
        local lines = {}
        for _, card in ipairs(due_cards(g, os.date("%Y-%m-%d"))) do
          lines[#lines + 1] = card.q
        end
        return lines
      end,
    },
  },

  activate = function(g, date)
    if date == os.date("%Y-%m-%d") then
      review(g)
    end
  end,

  widget = calendar,
}
