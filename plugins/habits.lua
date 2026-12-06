-- A weekly grid of daily habits. Each line of the habits note is
-- `- name` (done or not), `- name 8` (a count) or `- name 5m` (a duration).

local DAY = 86400
local DAYS = { "S", "M", "T", "W", "T", "F", "S" }

local config = settings { file = "Habits/habits.md" }

local function minutes(text)
  local amount, unit = text:match("^(%d+%.?%d*)%s*([mh]?)$")
  if amount then
    return tonumber(amount) * (unit == "h" and 60 or 1)
  end
end

local function habits(g)
  local ok, body = pcall(g.files.read, config.file)
  local found = {}
  for line in (ok and body or ""):gmatch("[^\n]+") do
    local item = line:match("^%s*[-*]%s+(.-)%s*$")
    if item and item ~= "" then
      local name, target = item:match("^(.-)%s+(%S+)$")
      if target and target:match("^%d+$") then
        found[#found + 1] = { name = name, kind = "count", target = tonumber(target) }
      elseif target and target:match("^%d+[mh]$") then
        found[#found + 1] = { name = name, kind = "duration", target = minutes(target) }
      else
        found[#found + 1] = { name = item, kind = "check", target = 1 }
      end
    end
  end
  return found
end

local function find(g, name)
  for _, habit in ipairs(habits(g)) do
    if habit.name == name then
      return habit
    end
  end
end

local function label(habit, amount)
  if not amount then
    return "·"
  elseif habit.kind == "check" then
    return "✓"
  elseif habit.kind == "duration" and amount >= 60 then
    return ("%gh"):format(amount // 6 / 10)
  elseif habit.kind == "duration" then
    return ("%dm"):format(amount)
  end
  return ("%d"):format(amount)
end

local function pad(text, width)
  return (" "):rep(width - utf8.len(text)) .. text
end

local function week(g)
  local now = os.date("*t")
  local sunday = os.time {
    year = now.year,
    month = now.month,
    day = now.day - now.wday + 1 + 7 * (g.state.get("week") or 0),
    hour = 12,
  }
  local dates = {}
  for i = 0, 6 do
    dates[#dates + 1] = os.date("%Y-%m-%d", sunday + i * DAY)
  end
  return dates
end

local function shift(g, weeks)
  g.state.set("week", math.min((g.state.get("week") or 0) + weeks, 0))
end

local function edit(g)
  g.files.create(config.file, "# Habits\n\n- stretch\n- read 20m\n- water 8\n")
  g.open(config.file)
end

local function log(g, date, habit)
  local entries = g.state.get("log") or {}
  local day = entries[date] or {}
  if habit.kind == "check" then
    day[habit.name] = not day[habit.name] and 1 or nil
  else
    local unit = habit.kind == "duration" and " (5, 5m, 1h)" or ""
    local reply = g.ask(("%s on %s, aiming for %s%s\nblank clears"):format(
      habit.name, date, label(habit, habit.target), unit))
    day[habit.name] = habit.kind == "duration" and minutes(reply) or tonumber(reply)
  end
  entries[date] = next(day) and day or nil
  g.state.set("log", entries)
end

local function grid(g)
  local list = habits(g)
  if #list == 0 then
    return { title = "habits", lines = { "no habits yet", { text = "e to add some", style = "dim" } } }
  end
  local entries = g.state.get("log") or {}
  local today = os.date("%Y-%m-%d")
  local width = 5
  for _, habit in ipairs(list) do
    width = math.max(width, utf8.len(habit.name))
  end
  local dates = week(g)
  local header = { (" "):rep(width) }
  for i, date in ipairs(dates) do
    header[#header + 1] = { text = ("  %s "):format(DAYS[i]), style = date == today and "attention" or nil }
  end
  local lines = { header }
  local totals = {}
  for _, habit in ipairs(list) do
    local line = { habit.name .. (" "):rep(width - utf8.len(habit.name)) }
    for _, date in ipairs(dates) do
      local amount = (entries[date] or {})[habit.name]
      local share = math.min((amount or 0) / habit.target, 1)
      totals[date] = (totals[date] or 0) + share / #list
      line[#line + 1] = " "
      line[#line + 1] = {
        text = pad(label(habit, amount), 3),
        value = date .. "|" .. habit.name,
        shade = (amount or date < today) and share or nil,
        style = date > today and "dim" or nil,
      }
    end
    lines[#lines + 1] = line
  end
  local score = { { text = "score" .. (" "):rep(width - 5), style = "dim" } }
  for _, date in ipairs(dates) do
    score[#score + 1] = { text = date > today and "    " or ("%4d"):format(totals[date] * 100 // 1), style = "dim" }
  end
  lines[#lines + 1] = score
  return { title = ("habits · week of %s"):format(dates[1]), lines = lines }
end

return {
  creates = config.file:match("^(.*)/"),

  commands = {
    edit = { help = "edit the habit list", key = "e", run = edit },
    earlier = { help = "show the previous week", key = "[", run = function(g) shift(g, -1) end },
    later = { help = "show the next week", key = "]", run = function(g) shift(g, 1) end },
  },

  activate = function(g, cell)
    local date, name = (cell or ""):match("^(.-)|(.*)$")
    local habit = name and find(g, name)
    if habit and date <= os.date("%Y-%m-%d") then
      log(g, date, habit)
    end
  end,

  widget = grid,
}
