-- AE expression helpers, written in Luau so users can read how they work.
-- wiggle, random, noise, valueAtTime, loopOut and loopIn come from Rust (expr.rs).

function clamp(x, lo, hi)
	return math.clamp(x, math.min(lo, hi), math.max(lo, hi))
end

local function remap(t, a, b, x, y, shape)
	if a == b then
		return if t < a then x else y
	end
	local u = math.clamp((t - a) / (b - a), 0, 1)
	return x + (y - x) * shape(u)
end

-- linear(t, a, b, x, y) or linear(t, x, y) for t in 0..1, like AE
local function maker(shape)
	return function(t, a, b, x, y)
		if x == nil then
			return remap(t, 0, 1, a, b, shape)
		end
		return remap(t, a, b, x, y, shape)
	end
end

linear = maker(function(u) return u end)
ease = maker(function(u) return u * u * (3 - 2 * u) end)
easeIn = maker(function(u) return u * u end)
easeOut = maker(function(u) return 1 - (1 - u) * (1 - u) end)

function degreesToRadians(d) return math.rad(d) end
function radiansToDegrees(r) return math.deg(r) end
