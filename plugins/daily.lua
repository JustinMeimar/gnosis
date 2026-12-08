-- Today's note at `<dir>/<year>/<MM_Month>/<date>.md`, seeded from the template
-- setting, with a word count against the goal and the last week at a glance.

local DAY = 86400

local config = ...

local function words(text)
  local count = 0
  for _ in text:gmatch("%S+") do
    count = count + 1
  end
  return count
end

local function render(template)
  return (template:gsub("{{(%w+)}}", { time = os.date("%H:%M"), goal = tostring(config.goal) }))
end

local TEMPLATE_WORDS = words(render(config.template))

local function path(time)
  return ("%s/%s/%s.md"):format(config.dir, os.date("%Y/%m_%B", time), os.date("%Y-%m-%d", time))
end

local function existing(ctx, time)
  local flat = ("%s/%s.md"):format(config.dir, os.date("%Y-%m-%d", time))
  for _, candidate in ipairs({ path(time), flat }) do
    if ctx.stat(candidate) then
      return candidate
    end
  end
end

local function written(ctx, time)
  local note = existing(ctx, time)
  return note and math.max(words(ctx.read(note)) - TEMPLATE_WORDS, 0)
end

local function today(ctx)
  local note = existing(ctx, os.time())
  if not note then
    note = path(os.time())
    ctx.write(note, render(config.template))
  end
  ctx.open(note)
end

local function bar(count)
  local filled = math.min(math.floor(count / config.goal * config.width), config.width)
  return ("█"):rep(filled) .. ("░"):rep(config.width - filled)
end

local function week(ctx)
  local spans = {}
  for back = 6, 0, -1 do
    local time = os.time() - back * DAY
    local count = written(ctx, time)
    local mark = not count and "·" or count >= config.goal and "✓" or "○"
    if #spans > 0 then
      spans[#spans + 1] = " "
    end
    spans[#spans + 1] = {
      text = os.date("%a", time):sub(1, 2) .. mark,
      style = back == 0 and "attention" or (not count and "dim" or nil),
    }
  end
  return spans
end

return {
  commands = { today = today },
  activate = today,

  widget = function(ctx)
    local count = written(ctx, os.time())
    local lines
    if not count then
      lines = { { text = "no note yet · enter to start", value = "today", style = "dim" } }
    elseif count >= config.goal then
      lines = { { text = ("%s %d ✓"):format(bar(count), count), value = "today" } }
    else
      lines = { { text = ("%s %d/%d"):format(bar(count), count, config.goal), value = "today" } }
    end
    lines[2] = week(ctx)
    return { title = os.date("daily · %a %b %d"), lines = lines }
  end,
}
