-- A weekly grid of daily habits. Habits/habits.md lists what you track:
-- `- name` (done or not), `- name: 8 glasses` (a count) or `- name: 20m`
-- (a duration). Each week's log lives in Habits/<year>-W<week>.md as
-- `- 2026-12-07 name` or `- 2026-12-07 name: 25m`.

local DAY = 86400
local DAYS = { "M", "T", "W", "T", "F", "S", "S" }

local config = ...

local function definitions()
  return config.dir .. "/habits.md"
end

local function stamp(date)
  local year, month, day = date:match("^(%d+)-(%d+)-(%d+)$")
  return os.time { year = tonumber(year), month = tonumber(month), day = tonumber(day), hour = 12 }
end

local function isoweek(date)
  return os.date("%G-W%V", stamp(date))
end

local function note(date)
  return ("%s/%s.md"):format(config.dir, isoweek(date))
end

local function quantity(text)
  local amount, unit = text:match("^(%d+%.?%d*)([mh]?)%f[%W]")
  if amount then
    return tonumber(amount) * (unit == "h" and 60 or 1), unit ~= ""
  end
end

local function bullet(line)
  local item = line:match("^%s*[-*]%s+(.-)%s*$")
  return item ~= "" and item or nil
end

local function split(item)
  local name, target = item:match("^(.-)%s*:%s*(.+)$")
  return name or item, target
end

local function lines(ctx, path)
  local ok, body = pcall(ctx.read, path)
  local found = {}
  for line in (ok and body:gsub("\n?$", "\n") or ""):gmatch("(.-)\n") do
    found[#found + 1] = line
  end
  return found, ok
end

local function habits(ctx)
  local found = {}
  for _, line in ipairs(lines(ctx, definitions())) do
    local item = bullet(line)
    if item then
      local name, target = split(item)
      local amount, timed = quantity(target or "")
      if amount then
        found[#found + 1] = { name = name, kind = timed and "duration" or "count", target = amount }
      else
        found[#found + 1] = { name = item, kind = "check", target = 1 }
      end
    end
  end
  return found
end

local function entry(line)
  local date, rest = (bullet(line) or ""):match("^(%d%d%d%d%-%d%d%-%d%d)%s+(.+)$")
  if date then
    local name, amount = split(rest)
    return { date = date, name = name, amount = amount and quantity(amount) or 1 }
  end
end

local function tally(ctx, date)
  local totals = {}
  for _, line in ipairs(lines(ctx, note(date))) do
    local logged = entry(line)
    if logged then
      local day = totals[logged.date] or {}
      day[logged.name] = (day[logged.name] or 0) + logged.amount
      totals[logged.date] = day
    end
  end
  return totals
end

local function find(ctx, name)
  for _, habit in ipairs(habits(ctx)) do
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

local function week(ctx)
  local now = os.date("*t")
  local monday = os.time {
    year = now.year,
    month = now.month,
    day = now.day - (now.wday + 5) % 7 + 7 * (ctx.load("week") or 0),
    hour = 12,
  }
  local dates = {}
  for i = 0, 6 do
    dates[#dates + 1] = os.date("%Y-%m-%d", monday + i * DAY)
  end
  return dates
end

local function shift(ctx, weeks)
  ctx.save("week", math.min((ctx.load("week") or 0) + weeks, 0))
end

local function edit(ctx)
  if not ctx.stat(definitions()) then
    ctx.write(definitions(), "# Habits\n\n- stretch\n- read: 20m\n- water: 8 glasses\n")
  end
  ctx.open(definitions())
end

local function record(ctx, date, name, amount)
  local path = note(date)
  local existing, ok = lines(ctx, path)
  local kept = ok and {} or { "# " .. isoweek(date), "" }
  for _, line in ipairs(existing) do
    local logged = entry(line)
    if not (logged and logged.date == date and logged.name == name) then
      kept[#kept + 1] = line
    end
  end
  if amount then
    kept[#kept + 1] = ("- %s %s%s"):format(date, name, amount)
  end
  ctx.write(path, table.concat(kept, "\n") .. "\n")
end

local function open(ctx)
  local path = note(week(ctx)[1])
  if not ctx.stat(path) then
    ctx.write(path, ("# %s\n\n"):format(isoweek(week(ctx)[1])))
  end
  ctx.open(path)
end

local function log(ctx, date, habit)
  if habit.kind == "check" then
    local done = (tally(ctx, date)[date] or {})[habit.name]
    record(ctx, date, habit.name, not done and "" or nil)
    return
  end
  local unit = habit.kind == "duration" and " (5, 5m, 1h)" or ""
  local reply = ctx.ask(("%s on %s, aiming for %s%s\nblank clears"):format(
    habit.name, date, label(habit, habit.target), unit))
  local amount = quantity(reply or "")
  local text = amount and (habit.kind == "duration" and ("%gm"):format(amount) or ("%g"):format(amount))
  record(ctx, date, habit.name, text and ": " .. text)
end

local function grid(ctx)
  local list = habits(ctx)
  if #list == 0 then
    return { title = "habits", lines = { "no habits yet", { text = "e to add some", style = "dim" } } }
  end
  local dates = week(ctx)
  local entries = tally(ctx, dates[1])
  local today = os.date("%Y-%m-%d")
  local width = 5
  for _, habit in ipairs(list) do
    width = math.max(width, utf8.len(habit.name))
  end
  local header = { (" "):rep(width) }
  for i, date in ipairs(dates) do
    header[#header + 1] = { text = ("  %s "):format(DAYS[i]), style = date == today and "attention" or nil }
  end
  local rows = { header }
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
    rows[#rows + 1] = line
  end
  local score = { { text = "score" .. (" "):rep(width - 5), style = "dim" } }
  for _, date in ipairs(dates) do
    score[#score + 1] = { text = date > today and "    " or ("%4d"):format(totals[date] * 100 // 1), style = "dim" }
  end
  rows[#rows + 1] = score
  return { title = ("habits · %s"):format(isoweek(dates[1])), lines = rows }
end

return {
  commands = {
    edit = edit,
    log = open,
    earlier = function(ctx) shift(ctx, -1) end,
    later = function(ctx) shift(ctx, 1) end,
  },

  activate = function(ctx, cell)
    local date, name = (cell or ""):match("^(.-)|(.*)$")
    local habit = name and find(ctx, name)
    if habit and date <= os.date("%Y-%m-%d") then
      log(ctx, date, habit)
    end
  end,

  widget = grid,
}
