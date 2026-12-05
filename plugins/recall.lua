-- Spaced repetition over `question :: answer` lines anywhere in the vault.

local DAY = 86400

local config = settings { intervals = { 1, 2, 4, 8, 16, 32 }, per_session = 5, weeks = 16 }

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

return {
  every = "1d",

  run = review,

  commands = {
    quiz = { help = "review due cards now", key = "r", run = review },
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

  widget = function(g)
    local scores = g.state.get("scores") or {}
    local now = os.time()
    local weekday = tonumber(os.date("%u", now))
    local start = now - ((config.weeks - 1) * 7 + weekday - 1) * DAY
    local rows = {}
    for day = 1, 7 do rows[day] = {} end
    for i = 0, config.weeks * 7 - 1 do
      local t = start + i * DAY
      local score = scores[os.date("%Y-%m-%d", t)]
      rows[i % 7 + 1][i // 7 + 1] = t > now and -1 or score and 0.25 + 0.75 * score or 0
    end
    return { kind = "grid", title = "recall", rows = rows }
  end,
}
