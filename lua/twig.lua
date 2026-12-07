-- twig: a lightweight project tree for Rex.
-- Written by `twig setup-rex`; it is overwritten on every run, so configure
-- twig through the setup{} call in init.lua instead of editing this file.
--
--   require("twig").setup{
--     bin   = "/path/to/twig",   -- the twig binary (setup-rex fills this in)
--     key   = "cmd+shift+e",     -- open / focus / close the tree; false to unbind
--     find_key = "cmd+shift+o",  -- Go to File in this tab's tree (opening one if needed); false to unbind
--     width = 0.25,              -- share of the Rex tab the tree first opens at (later: as you left it)
--     wider_key = "ctrl+cmd+right", narrower_key = "ctrl+cmd+left",  -- resize the tree; false to unbind
--     step = 0.05, min_width = 0.10, max_width = 0.60,
--     icons = true,              -- Nerd Font file icons; false if your font has none
--     theme = nil,               -- a syntect theme for the viewer, e.g. "Solarized (dark)"; nil follows Rex's light/dark appearance
--   }

local M = {}

local TERMINAL = "com.superlogical.terminal"
local TREE = "twig"
-- What the tree reads as "open Go to File": F12, typed into its terminal.
local FIND_INPUT = "\27[24~"
local VIEWER = "twig viewer"
-- The OS of the twig that `bin` names; setup-rex fills it in.
local BUILT_FOR = "@TWIG_OS@"
-- Starts the tree. Rex runs the pane on the Rex server that owns the session, which for a remote
-- Rex server isn't the machine whose twig `bin` names (and whose path may not exist there,
-- or, as with OrbStack, run the binary back on the Mac). So `bin` is used only on a host of
-- the same OS where it exists; anywhere else, the twig on that host's PATH.
local LAUNCH = [[
case "$(uname -s)" in Darwin) os=macos ;; Linux) os=linux ;; *) os=other ;; esac
b=twig
if [ "$os" = "$1" ] && [ -x "$2" ]; then b=$2; fi
shift 2
if ! command -v "$b" >/dev/null 2>&1; then
  echo "twig isn't installed on $(hostname): install it there and run twig setup-rex."
  exit 127
fi
exec "$b" "$@"
]]

local function blocks()
  local res = rex.session.list_blocks{}
  return res and res.blocks or {}
end

local function block_info(block_id)
  for _, b in ipairs(blocks()) do
    if b.block_id == block_id then return b end
  end
end

-- The terminal the tree follows: the focused block if it is a plain terminal,
-- otherwise the first plain terminal in the same Rex tab.
local function terminal_in(window_id, preferred)
  local fallback
  for _, b in ipairs(blocks()) do
    if b.window_id == window_id and b.placement == "placed"
       and b.label ~= TREE and b.label ~= VIEWER
       and b.creator_name == TERMINAL then
      if b.block_id == preferred then return b.block_id end
      fallback = fallback or b.block_id
    end
  end
  return fallback
end

local function tree_in(window_id)
  for _, b in ipairs(blocks()) do
    if b.window_id == window_id and b.label == TREE and b.placement == "placed" then
      return b.block_id
    end
  end
end

-- The root of the tab's tiled layout, so a split before it spans the tab's full height.
local function layout_root(window_id, fallback)
  local view = rex.session.view{}
  for _, w in ipairs(view and view.windows or {}) do
    if w.window_id == window_id then
      for _, layer in ipairs(w.layers or {}) do
        if layer.kind == "tiled" and layer.layout then
          local l = layer.layout
          return (l.split and l.split.split_id) or l.block_id or fallback
        end
      end
    end
  end
  return fallback
end

local function cwd_of(block_id)
  local p = rex.block.call(TERMINAL, "process", { block_id = block_id })
  if p and p.foreground and p.foreground.cwd then return p.foreground.cwd end
  if p and p.ancestors and p.ancestors[1] then return p.ancestors[1].cwd end
  return os.getenv("HOME")
end

function M.setup(opts)
  opts = opts or {}
  local bin = opts.bin or "twig"
  local width = opts.width or 0.25

  local function open_tree(focused, find)
    local win = focused.window_id
    local anchor = terminal_in(win, focused.block_id)
    local cwd = cwd_of(anchor or focused.block_id)
    -- The Mac app evens out a tab's splits when a pane opens (Settings > Interface >
    -- Splits & Focus > Autobalance splits, most likely) and overrides the ratio asked
    -- for here, so the tree re-applies its width itself once the layout has settled.
    local command = { "/bin/sh", "-c", LAUNCH, "twig", BUILT_FOR, bin, "tree", "--width", tostring(width) }
    if find then command[#command + 1] = "--find" end
    if opts.icons == false then command[#command + 1] = "--no-icons" end
    if opts.theme then
      command[#command + 1] = "--theme"
      command[#command + 1] = opts.theme
    end
    if anchor then
      command[#command + 1] = "--follow"
      command[#command + 1] = anchor
    end
    command[#command + 1] = cwd
    local res, err = rex.session.new_split{
      anchor_id = layout_root(win, focused.block_id),
      direction = "horizontal",
      side = "before",
      ratio = width,
      focus = true,
      layout = {
        block = {
          flavor = TERMINAL .. ".shell",
          label = TREE,
          options = { command = command, cwd = cwd },
        },
      },
    }
    if err then error(err, 0) end
    return res
  end

  rex.action{
    name = "twig_tree",
    title = "twig: Toggle Project Tree",
    description = "Open the project tree beside this terminal, focus it, or close it",
    keywords = "files project explorer git tree twig",
    run = function(ctx)
      local focused = ctx.block_id and block_info(ctx.block_id)
      if not focused then error("no focused block", 0) end
      local existing = tree_in(focused.window_id)
      if existing and existing ~= focused.block_id then
        rex.session.focus_block{ block_id = existing }
        return { focused = existing }
      elseif existing then
        rex.call("block.close", { session_id = ctx.session_id, block_id = existing })
        return { closed = existing }
      end
      return open_tree(focused)
    end,
  }

  rex.action{
    name = "twig_find",
    title = "twig: Go to File",
    description = "Fuzzy-find a project file in this tab's tree, opening the tree if needed",
    keywords = "find file fuzzy open quick goto twig",
    run = function(ctx)
      local focused = ctx.block_id and block_info(ctx.block_id)
      if not focused then error("no focused block", 0) end
      local existing = tree_in(focused.window_id)
      if existing then
        rex.session.focus_block{ block_id = existing }
        local _, err = rex.block.call(TERMINAL, "write", { block_id = existing, data = FIND_INPUT })
        if err then error(err, 0) end
        return { focused = existing }
      end
      return open_tree(focused, true)
    end,
  }

  local step, min_w, max_w = opts.step or 0.05, opts.min_width or 0.10, opts.max_width or 0.60

  -- The split whose first half is the tree, in this tab's layout.
  local function tree_split(window_id, tree)
    local function find(n)
      if not n or not n.split then return nil end
      local s = n.split
      if s.direction == "horizontal" and s.before.block_id == tree then return s end
      return find(s.before) or find(s.after)
    end
    for _, w in ipairs(rex.session.view{}.windows or {}) do
      if w.window_id == window_id then
        for _, l in ipairs(w.layers or {}) do
          local s = find(l.layout)
          if s then return s end
        end
      end
    end
  end

  local function first_block(n)
    if n.block_id then return n.block_id end
    return first_block(n.split.before)
  end

  -- Widens (+1) or narrows (-1) the tab's tree; the tree remembers the new width itself.
  local function resize(ctx, dir)
    local focused = ctx.block_id and block_info(ctx.block_id)
    if not focused then return end
    local tree = tree_in(focused.window_id)
    if not tree then return { tree = false } end
    local s = tree_split(focused.window_id, tree)
    if not s then return { tree = tree } end
    local want = math.max(min_w, math.min(max_w, (s.ratio or width) + dir * step))
    rex.session.resize_pane{ direction = "horizontal", before_block_id = tree,
                             after_block_id = first_block(s.after), ratio = want }
    return { ratio = want }
  end

  rex.action{
    name = "twig_wider", title = "twig: Widen Project Tree",
    description = "Make this tab's project tree wider", keywords = "twig tree width resize",
    run = function(ctx) return resize(ctx, 1) end,
  }
  rex.action{
    name = "twig_narrower", title = "twig: Narrow Project Tree",
    description = "Make this tab's project tree narrower", keywords = "twig tree width resize",
    run = function(ctx) return resize(ctx, -1) end,
  }

  if opts.key ~= false then
    rex.bind(opts.key or "cmd+shift+e", "twig_tree")
  end
  if opts.wider_key ~= false then
    rex.bind(opts.wider_key or "ctrl+cmd+right", "twig_wider")
  end
  if opts.narrower_key ~= false then
    rex.bind(opts.narrower_key or "ctrl+cmd+left", "twig_narrower")
  end
  if opts.find_key ~= false then
    rex.bind(opts.find_key or "cmd+shift+o", "twig_find")
  end
end

return M
