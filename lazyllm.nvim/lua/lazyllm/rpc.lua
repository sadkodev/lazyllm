local ipc = require("lazyllm.ipc")

local M = {}
local accepted = false

function M.start()
    ipc.on_message(function(msg)
        print('[LAZYLLM-DEBUG] rpc received msg.type=' .. tostring(msg and msg.type))

        -- Handle handshake result first
        if msg.type == "handshake_result" then
            if msg.accepted then
                accepted = true
                ipc.trigger_accepted()
                vim.schedule(function()
                    vim.notify("LazyLLM: Connected (project match)", vim.log.levels.INFO)
                end)
            else
                vim.schedule(function()
                    vim.notify(
                        string.format(
                            "LazyLLM: Project mismatch — nvim=%s lazylm=%s. Agent rejected connection.",
                            vim.fn.getcwd(), msg.our_cwd
                        ),
                        vim.log.levels.WARN
                    )
                end)
                -- Don't retry — disconnect and stop
                ipc.disconnect()
            end
            return
        end

        -- Only process agent commands after handshake accepted
        if not accepted then return end

        if msg.type == "replace_lines" then
            M.handle_replace_lines(msg)
        elseif msg.type == "insert_at" then
            M.handle_insert_at(msg)
        elseif msg.type == "release_lock" then
            ipc.send({ type = "applied", buffer_nr = 0, lines_changed = 0 })
        end
    end)
end

function M.handle_replace_lines(msg)
    if not vim.api.nvim_buf_is_valid(msg.buffer_nr) then
        ipc.send({ type = "error", message = "Buffer " .. msg.buffer_nr .. " no longer valid" })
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
        ipc.send({ type = "error", message = tostring(err) })
    else
        ipc.send({ type = "applied", buffer_nr = msg.buffer_nr, lines_changed = #msg.new_lines })
    end
end

function M.handle_insert_at(msg)
    if not vim.api.nvim_buf_is_valid(msg.buffer_nr) then
        ipc.send({ type = "error", message = "Buffer " .. msg.buffer_nr .. " no longer valid" })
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
        ipc.send({ type = "error", message = tostring(err) })
    else
        ipc.send({ type = "applied", buffer_nr = msg.buffer_nr, lines_changed = #lines })
    end
end

return M
