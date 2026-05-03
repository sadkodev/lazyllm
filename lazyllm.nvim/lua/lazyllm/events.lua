local ipc = require("lazyllm.ipc")

local M = {}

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

function M.setup(config)
    local group = vim.api.nvim_create_augroup("LazyLLM", { clear = true })

    -- Cursor movement (debounced)
    vim.api.nvim_create_autocmd({"CursorMoved", "CursorMovedI"}, {
        group = group,
        callback = debounce(function()
            local buf = vim.api.nvim_get_current_buf()
            local file = vim.api.nvim_buf_get_name(buf)
            if file == "" then return end
            local pos = vim.api.nvim_win_get_cursor(0)

            ipc.send({
                type = "CursorMoved",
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

    -- Text changes (immediate)
    vim.api.nvim_create_autocmd({"TextChanged", "TextChangedI"}, {
        group = group,
        callback = function()
            local buf = vim.api.nvim_get_current_buf()
            local file = vim.api.nvim_buf_get_name(buf)
            if file == "" then return end
            ipc.send({
                type = "TextChanged",
                file = file,
                buffer_nr = buf,
                dirty = vim.bo[buf].modified,
            })
        end,
    })

    -- CursorHold - user stopped typing
    vim.api.nvim_create_autocmd({"CursorHold", "CursorHoldI"}, {
        group = group,
        callback = function()
            local buf = vim.api.nvim_get_current_buf()
            local file = vim.api.nvim_buf_get_name(buf)
            if file == "" then return end
            local pos = vim.api.nvim_win_get_cursor(0)
            ipc.send({
                type = "CursorHold",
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

    -- File save
    vim.api.nvim_create_autocmd("BufWritePost", {
        group = group,
        callback = function(ev)
            ipc.send({
                type = "BufWritePost",
                file = ev.file,
                buffer_nr = ev.buf,
            })
        end,
    })

    -- Buffer enter
    vim.api.nvim_create_autocmd("BufEnter", {
        group = group,
        callback = function(ev)
            ipc.send({
                type = "BufEnter",
                file = ev.file,
                buffer_nr = ev.buf,
            })
        end,
    })
end

return M
