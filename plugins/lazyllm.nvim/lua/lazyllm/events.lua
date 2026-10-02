local ipc = require("lazyllm.ipc")

local M = {}
local events_registered = false

-- Buffer snapshots for diff tracking: [bufnr] = { lines }
local buffer_snapshots = {}

--- Check if a buffer should be tracked (real file buffers only)
local function should_track(buf)
	local file = vim.api.nvim_buf_get_name(buf)
	if file == "" then return false end
	-- Skip special buffer types (neo-tree, terminals, quickfix, etc.)
	local buftype = vim.bo[buf].buftype
	if buftype ~= "" then return false end
	return true
end

local function debounce(fn, delay_ms)
	local timer = nil
	return function(...)
		local args = { ... }
		if timer then
			timer:close()
		end
		timer = vim.uv.new_timer()
		timer:start(delay_ms, 0, function()
			timer:close()
			timer = nil
			vim.schedule(function()
				fn(unpack(args))
			end)
		end)
	end
end

--- Classify a single line of text change
local function classify_line(text)
	local t = vim.trim(text)
	if t == "" then return "added" end
	if t:match("^//") or t:match("^/%*") or t:match("^%*") or t:match("^#") or t:match("^%-%-") then
		return "comment"
	end
	if t:lower():match("console%.log") or t:lower():match("print%(") or t:lower():match("debugger") then
		return "debug"
	end
	if t:lower():match("todo") or t:lower():match("fixme") or t:lower():match("hack") then
		return "todo"
	end
	if t:match("^%s*function") or t:match("^%s*def ") or t:match("^%s*fn ") or t:match("^%s*class ") then
		return "function"
	end
	return "added"
end

--- Compute simple diff between old and new buffer lines
local function compute_changes(old_lines, new_lines, file)
	local changes = {}
	local max_lines = math.max(#old_lines, #new_lines)
	local i = 1

	while i <= max_lines do
		if old_lines[i] ~= new_lines[i] then
			local start_i = i
			while i <= max_lines and old_lines[i] ~= new_lines[i] do
				i = i + 1
			end
			local end_i = i - 1

			local kind = "modified"
			local descriptions = {}
			for j = start_i, end_i do
				if new_lines[j] then
					table.insert(descriptions, classify_line(new_lines[j]))
				end
			end

			local counts = {}
			for _, d in ipairs(descriptions) do
				counts[d] = (counts[d] or 0) + 1
			end
			local max_count = 0
			for d, c in pairs(counts) do
				if c > max_count then
					max_count = c
					kind = d
				end
			end

			local new_count = 0
			for j = start_i, end_i do
				if new_lines[j] then new_count = new_count + 1 end
			end
			local old_count = 0
			for j = start_i, end_i do
				if old_lines[j] then old_count = old_count + 1 end
			end

			if new_count > old_count + 1 then
				kind = "added"
			elseif old_count > new_count + 1 then
				kind = "deleted"
			end

			table.insert(changes, {
				kind = kind,
				start_line = start_i,
				end_line = end_i,
				description = kind,
			})
		else
			i = i + 1
		end
	end

	return changes
end

function M.setup_autocmds(config)
	if events_registered then
		return
	end
	events_registered = true

	local group = vim.api.nvim_create_augroup("LazyLLM", { clear = true })

	-- Take initial snapshot on BufEnter
	vim.api.nvim_create_autocmd("BufEnter", {
		group = group,
		callback = function(ev)
			local buf = ev.buf
			if not should_track(buf) then return end
			local file = ev.file
			buffer_snapshots[buf] = vim.api.nvim_buf_get_lines(buf, 0, -1, false)
			ipc.send({
				type = "buf_enter",
				file = file,
				buffer_nr = buf,
			})
		end,
	})

	vim.api.nvim_create_autocmd({ "CursorMoved", "CursorMovedI" }, {
		group = group,
		callback = debounce(function()
			local buf = vim.api.nvim_get_current_buf()
			if not should_track(buf) then return end
			local file = vim.api.nvim_buf_get_name(buf)
			local pos = vim.api.nvim_win_get_cursor(0)
			ipc.send({
				type = "cursor_moved",
				position = {
					file = file,
					line = pos[1],
					column = pos[2] + 1,
					buffer_nr = buf,
				},
				timestamp = vim.uv.hrtime(),
			})
		end, config.debounce_ms),
	})

	vim.api.nvim_create_autocmd({ "TextChanged", "TextChangedI" }, {
		group = group,
		callback = function()
			local buf = vim.api.nvim_get_current_buf()
			if not should_track(buf) then return end
			local file = vim.api.nvim_buf_get_name(buf)

			local old_lines = buffer_snapshots[buf] or {}
			local new_lines = vim.api.nvim_buf_get_lines(buf, 0, -1, false)
			local changes = compute_changes(old_lines, new_lines, file)

			buffer_snapshots[buf] = new_lines

			ipc.send({
				type = "text_changed",
				file = file,
				buffer_nr = buf,
				dirty = vim.bo[buf].modified,
				changes = changes,
				lines = new_lines,
			})
		end,
	})

	vim.api.nvim_create_autocmd({ "CursorHold", "CursorHoldI" }, {
		group = group,
		callback = function()
			local buf = vim.api.nvim_get_current_buf()
			if not should_track(buf) then return end
			local file = vim.api.nvim_buf_get_name(buf)
			local pos = vim.api.nvim_win_get_cursor(0)
			ipc.send({
				type = "cursor_hold",
				position = {
					file = file,
					line = pos[1],
					column = pos[2] + 1,
					buffer_nr = buf,
				},
				timestamp = vim.uv.hrtime(),
			})
		end,
	})

	vim.api.nvim_create_autocmd("BufWritePost", {
		group = group,
		callback = function(ev)
			if not should_track(ev.buf) then return end
			ipc.send({
				type = "buf_write_post",
				file = ev.file,
				buffer_nr = ev.buf,
			})
		end,
	})
end

return M
