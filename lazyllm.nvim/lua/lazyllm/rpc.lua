local ipc = require("lazyllm.ipc")

local M = {}
local accepted = false

function M.start()
    ipc.on_message(function(msg)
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
        elseif msg.type == "exec_command" then
            M.handle_exec_command(msg)
        elseif msg.type == "get_lines" then
            M.handle_get_lines(msg)
        elseif msg.type == "get_diagnostics" then
            M.handle_get_diagnostics(msg)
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

function M.handle_exec_command(msg)
    local cmd = msg.command or ""
    local mode = msg.mode or "cmd"
    
    if cmd == "" then
        ipc.send({ type = "error", message = "Empty command" })
        return
    end

    local ok, result = pcall(function()
        if mode == "lua" then
            return tostring(vim.api.nvim_exec_lua(cmd, {}))
        else
            local out = vim.api.nvim_exec2(cmd, { output = true })
            return out.output or ""
        end
    end)
    
    if not ok then
        ipc.send({ type = "error", message = tostring(result) })
    else
        ipc.send({ type = "command_output", output = tostring(result) })
    end
end

function M.handle_get_lines(msg)
    if not vim.api.nvim_buf_is_valid(msg.buffer_nr) then
        ipc.send({ type = "error", message = "Buffer " .. msg.buffer_nr .. " no longer valid" })
        return
    end

    local ok, lines = pcall(
        vim.api.nvim_buf_get_lines,
        msg.buffer_nr,
        msg.start_line,
        msg.end_line,
        false
    )
    
    if not ok then
        ipc.send({ type = "error", message = tostring(lines) })
    else
        ipc.send({ type = "lines", lines = lines })
    end
end

function M.handle_get_diagnostics(msg)
    local bufnr = msg.buffer_nr or vim.api.nvim_get_current_buf()
    
    if not vim.api.nvim_buf_is_valid(bufnr) then
        ipc.send({ type = "error", message = "Buffer " .. bufnr .. " no longer valid" })
        return
    end

    local ok, diagnostics = pcall(vim.diagnostic.get, bufnr)
    if not ok then
        ipc.send({ type = "error", message = tostring(diagnostics) })
        return
    end

    -- Format diagnostics nicely
    local formatted = {}
    for _, d in ipairs(diagnostics) do
        local severity = ""
        if d.severity == vim.diagnostic.severity.ERROR then severity = "ERROR"
        elseif d.severity == vim.diagnostic.severity.WARN then severity = "WARN"
        elseif d.severity == vim.diagnostic.severity.INFO then severity = "INFO"
        elseif d.severity == vim.diagnostic.severity.HINT then severity = "HINT"
        end
        
        table.insert(formatted, string.format(
            "%s (L%d, C%d): %s",
            severity,
            (d.lnum or 0) + 1,
            (d.col or 0) + 1,
            d.message or ""
        ))
    end
    
    local output
    if #formatted == 0 then
        output = "No diagnostics found."
    else
        output = table.concat(formatted, "\n")
    end
    
    ipc.send({ type = "command_output", output = output })
end

return M
