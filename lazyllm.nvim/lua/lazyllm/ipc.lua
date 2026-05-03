local M = {}

local pipe        -- vim.uv pipe handle
local pending = "" -- pending read buffer
local recv_callback = nil

function M.connect(socket_path)
    if pipe then pipe:close() end

    pipe = vim.uv.new_pipe(false)
    if not pipe then
        vim.schedule(function()
            vim.notify("LazyLLM: Cannot create pipe", vim.log.levels.ERROR)
        end)
        return
    end

    pipe:connect(socket_path, function(err)
        if err then
            vim.schedule(function()
                vim.notify("LazyLLM: Failed to connect to agent. Retrying in 2s...", vim.log.levels.WARN)
            end)
            local timer = vim.uv.new_timer()
            timer:start(2000, 0, function()
                timer:close()
                M.connect(socket_path)
            end)
            return
        end
        vim.schedule(function()
            vim.notify("LazyLLM: Connected to agent", vim.log.levels.INFO)
        end)
        M.start_read(pipe)
    end)
end

function M.start_read(p)
    p:read_start(function(err, data)
        if err then
            vim.schedule(function()
                vim.notify("LazyLLM: Read error: " .. err, vim.log.levels.ERROR)
            end)
            M.connect(M.config and M.config.socket_path or "/tmp/lazyllm-nvim.sock")
            return
        end
        if data then
            pending = pending .. data
            M.process_buffer()
        end
    end)
end

function M.process_buffer()
    while #pending >= 4 do
        local len = string.unpack(">I4", pending)
        if #pending < 4 + len then break end

        local payload = pending:sub(5, 4 + len)
        pending = pending:sub(5 + len)

        local ok, msg = pcall(vim.mpack.decode, payload)
        if ok and recv_callback then
            vim.schedule(function()
                recv_callback(msg)
            end)
        end
    end
end

function M.on_message(callback)
    recv_callback = callback
end

function M.send(msg)
    if not pipe then return false end
    local packed = vim.mpack.encode(msg)
    local header = string.pack(">I4", #packed)
    pipe:write(header .. packed, function(write_err)
        if write_err then
            vim.schedule(function()
                vim.notify("LazyLLM: Write error: " .. write_err, vim.log.levels.ERROR)
            end)
        end
    end)
    return true
end

return M
