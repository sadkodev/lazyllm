local ipc = require("lazyllm.ipc")

local M = {}

function M.start()
    ipc.on_message(function(msg)
        if msg.type == "ReplaceLines" then
            M.handle_replace_lines(msg)
        elseif msg.type == "InsertAt" then
            M.handle_insert_at(msg)
        elseif msg.type == "ReleaseLock" then
            ipc.send({ type = "Applied", buffer_nr = 0, lines_changed = 0 })
        end
    end)
end

function M.handle_replace_lines(msg)
    if not vim.api.nvim_buf_is_valid(msg.buffer_nr) then
        ipc.send({ type = "Error", message = "Buffer " .. msg.buffer_nr .. " no longer valid" })
        return
    end

    local ok, err = pcall(
        vim.api.nvim_buf_set_lines,
        msg.buffer_nr,
        msg.start_line,
        msg.end_line,
        false,
        msg.new_lines
    )
    if not ok then
        ipc.send({ type = "Error", message = tostring(err) })
    else
        ipc.send({ type = "Applied", buffer_nr = msg.buffer_nr, lines_changed = #msg.new_lines })
        vim.schedule(function()
            vim.notify(
                "LazyLLM Agent: Applied " .. #msg.new_lines .. " lines to buffer " .. msg.buffer_nr,
                vim.log.levels.INFO
            )
        end)
    end
end

function M.handle_insert_at(msg)
    if not vim.api.nvim_buf_is_valid(msg.buffer_nr) then
        ipc.send({ type = "Error", message = "Buffer " .. msg.buffer_nr .. " no longer valid" })
        return
    end

    local lines = vim.split(msg.text, "\n", true)
    local ok, err = pcall(
        vim.api.nvim_buf_set_lines,
        msg.buffer_nr,
        msg.line,
        msg.line,
        false,
        lines
    )
    if not ok then
        ipc.send({ type = "Error", message = tostring(err) })
    else
        ipc.send({ type = "Applied", buffer_nr = msg.buffer_nr, lines_changed = #lines })
    end
end

return M
