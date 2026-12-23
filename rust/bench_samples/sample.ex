defmodule App.CounterLive do
  use Phoenix.LiveView
  alias App.{Repo, User}

  @doc "Counts things"
  @spec count(integer(), keyword()) :: {:ok, integer()}
  def count(n, opts \\ []) when is_integer(n) and n > 0 do
    # Sum the range
    total = 1..n |> Enum.map(fn x -> x * 2 end) |> Enum.sum()
    {:ok, total + Keyword.get(opts, :offset, 0)}
  end

  def render(assigns) do
    ~H"""
    <div class="counter" id={@id}>
      <button phx-click="inc">Count: {@count}</button>
    </div>
    """
  end

  defp name(%User{name: name}), do: "Hello #{name}" <> ~s(!)
end
