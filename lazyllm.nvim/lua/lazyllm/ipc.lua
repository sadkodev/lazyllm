local M = {}

local pipe
local pending = ""
local recv_callback = nil
local on_accepted = nil
local config_ref = nil

function M.connect(socket_path)
    config_ref = socket_path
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
                vim.notify("LazyLLM: agent not running - socket not found", vim.log.levels.WARN)
            end)
            return
        end

        M.start_read(pipe)

        -- Send handshake immediately after connecting
        vim.schedule(function()
            M.send_handshake()
        end)
    end)
end

function M.send_handshake()
    M.send({
        type = "Handshake",
        cwd = vim.fn.getcwd(),
    })
end

function M.start_read(p)
    p:read_start(function(err, data)
        if err then
            vim.schedule(function()
                vim.notify("LazyLLM: Read error: " .. err, vim.log.levels.ERROR)
            end)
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

function M.on_accepted(callback)
    on_accepted = callback
end

function M.trigger_accepted()
    if on_accepted then
        vim.schedule(on_accepted)
    end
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

function M.disconnect()
    if pipe then
        pipe:close()
        pipe = nil
    end
end

return M
